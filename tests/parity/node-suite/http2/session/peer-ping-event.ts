import http2 from "node:http2";
import net from "node:net";

// A session tells the program of a PING of its peer, and answers it.
const frame = (type: number, flags: number, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  return Buffer.concat([head, payload]);
};
const pings = Buffer.concat([frame(4, 0), frame(6, 0, Buffer.from("abcdefgh")), frame(6, 0, Buffer.from("12345678"))]);

async function answers(socket: net.Socket, skip: number) {
  const got: string[] = [];
  let input = Buffer.alloc(0);
  await new Promise<void>((done) => {
    socket.on("data", (data: Buffer) => {
      input = Buffer.concat([input, data]);
      if (input.length < skip) return;
      input = input.subarray(skip);
      skip = 0;
      while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
        const end = 9 + input.readUIntBE(0, 3);
        if (input[3] === 6) got.push(`${input[4]} ${input.toString("latin1", 9, end)}`);
        input = input.subarray(end);
      }
      if (got.length === 2) done();
    });
  });
  return got.join(", ");
}

const heard = (session: any) =>
  new Promise<string>((done) => {
    const got: string[] = [];
    session.on("ping", function (this: any, ...args: any[]) {
      got.push(`${args.length} ${Buffer.isBuffer(args[0])} ${args[0]} ${this === session}`);
      if (got.length === 2) done(got.join(", "));
    });
  });

{
  const server = http2.createServer();
  const session = new Promise<string>((done) => server.on("session", (session) => heard(session).then(done)));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const peer = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  peer.write(Buffer.concat([Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), pings]));
  console.log("server answers", await answers(peer, 0));
  console.log("server session", await session);
  peer.destroy();
  await new Promise<void>((done) => server.close(() => done()));
}
{
  const server = net.createServer();
  const peer = new Promise<net.Socket>((done) => server.on("connection", done));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const client = http2.connect(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`);
  client.on("error", () => {});
  const session = heard(client);
  const socket = await peer;
  socket.on("error", () => {});
  socket.write(pings);
  console.log("client answers", await answers(socket, 24));
  console.log("client session", await session);
  client.destroy();
  server.close();
}
