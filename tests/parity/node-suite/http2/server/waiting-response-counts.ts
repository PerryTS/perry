import http2 from "node:http2";

// A response that waits for its client counts towards `maxSessionMemory`: the
// connection takes no new stream until the client has read it.
async function run(name: string, options: http2.ServerOptions) {
  const server = http2.createServer(options);
  server.on("stream", (stream, headers) => {
    stream.on("error", () => {});
    stream.respond({ ":status": 200 });
    stream.end(headers[":path"] === "/big" ? "x".repeat(12e6) : "small");
  });
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  client.on("error", () => {});
  const small = () =>
    new Promise<string>((done) => {
      const stream = client.request({ ":path": "/small" });
      let text = "";
      stream.setEncoding("utf8");
      stream.on("data", (data) => (text += data));
      stream.on("end", () => done(text));
      stream.on("error", (error) => done(error.message));
    });
  const big = client.request({ ":path": "/big" });
  await new Promise((response) => big.once("response", response));
  await new Promise((done) => setTimeout(done, 200));
  console.log(name, "waiting:", await small());
  let length = 0;
  big.on("data", (data) => (length += data.length));
  await new Promise((end) => big.once("end", end));
  console.log(name, "read:", length, await small());
  await new Promise<void>((closed) => client.close(() => closed()));
  await new Promise<void>((closed) => server.close(() => closed()));
}

await run("default", {});
await run("more", { maxSessionMemory: 100 });
