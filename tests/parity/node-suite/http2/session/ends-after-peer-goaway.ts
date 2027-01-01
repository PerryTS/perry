// A client that says goodbye while it waits for a response gets the response,
// and then the end of the connection: the server does not wait for the client.
import * as http2 from "node:http2";
import * as net from "node:net";

const frame = (type: number, flags: number, stream: number, body = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(body.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(stream, 5);
  return Buffer.concat([head, body]);
};
const request = Buffer.concat([Buffer.from([0x82, 0x86, 0x84, 0x41, 6]), Buffer.from("a.test")]);

for (const body of ["text", "", "pieces"]) {
  const server = http2.createServer();
  const log: string[] = [];
  server.on("session", (session) => session.on("close", () => log.push("session close")));
  server.on("stream", (stream: any) => {
    stream.on("close", () => log.push("stream close"));
    setTimeout(() => {
      stream.respond({ ":status": 200 }, { endStream: body === "" });
      if (body === "pieces") stream.write("more");
      if (body !== "") stream.end(body);
    }, 30);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const peer = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  const chunks: Buffer[] = [];
  peer.on("data", (chunk) => chunks.push(chunk as Buffer));
  const hello = [Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0), frame(4, 1, 0)];
  peer.write(Buffer.concat([...hello, frame(1, 5, 1, request), frame(7, 0, 0, Buffer.alloc(8))]));
  const ended = await Promise.race([
    new Promise((done) => peer.on("close", () => done("ended"))),
    new Promise((done) => setTimeout(() => done("still open"), 1000)),
  ]);
  const types: number[] = [];
  for (let rest = Buffer.concat(chunks); rest.length >= 9; rest = rest.subarray(9 + rest.readUIntBE(0, 3))) types.push(rest[3]);
  console.log(JSON.stringify(body), ended, types.filter((type) => type === 1 || type === 7).join());
  peer.destroy();
  await new Promise<void>((done) => server.close(() => done()));
  console.log(log.join(", "));
}

// The server waits for the end of a client that still sends after its own end.
const server = http2.createServer();
server.on("sessionError", (error: any) => console.log("sessionError", error.code));
server.on("session", (session) => session.on("close", () => console.log("session close")));
server.on("stream", (stream: any) => {
  stream.respond();
  stream.end("last");
  stream.session.close();
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const peer = net.connect({ port: (server.address() as net.AddressInfo).port, host: "127.0.0.1", allowHalfOpen: true });
peer.on("error", (error: any) => console.log("peer error", error.code));
peer.resume();
const hello = [Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0), frame(4, 1, 0)];
peer.write(Buffer.concat([...hello, frame(1, 5, 1, request)]));
await new Promise<void>((done) => peer.on("end", () => done()));
console.log("peer end");
for (let i = 0; i < 3; i++) {
  await new Promise((done) => setTimeout(done, 20));
  peer.write(frame(6, 0, 0, Buffer.alloc(8)));
}
console.log("peer ends");
peer.end();
await new Promise<void>((done) => peer.on("close", () => done()));
await new Promise<void>((done) => server.close(() => done()));
