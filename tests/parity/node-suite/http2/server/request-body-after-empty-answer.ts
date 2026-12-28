import http2 from "node:http2";

// A handler that answers without a body first and then reads the request gets
// all of the request body before `'end'`.
for (const status of [200, 204]) {
  const server = http2.createServer((request, response) => {
    response.writeHead(status);
    response.end();
    let length = 0;
    request.on("data", (chunk: Buffer) => (length += chunk.length));
    request.on("end", () => console.log(status, "read", length));
  });
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  client.on("error", () => {});
  const stream = client.request({ ":method": "POST" });
  stream.on("error", () => {});
  stream.resume();
  const closed = new Promise<void>((done) => stream.on("close", () => done()));
  stream.write(Buffer.alloc(200_000));
  setTimeout(() => {
    if (!stream.destroyed) stream.end(Buffer.alloc(200_000));
  }, 30);
  await closed;
  await new Promise((done) => setTimeout(done, 50));
  client.destroy();
  server.close();
}
