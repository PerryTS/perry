import http2 from "node:http2";
import net from "node:net";

// A session ends at a SETTINGS frame with more entries than maxSettings, 32
// by default.
const settings = (entries: number) => {
  const payload = Buffer.alloc(entries * 6);
  for (let i = 0; i < entries; i++) payload[i * 6 + 1] = 0x20;
  const head = Buffer.from([0, 0, 0, 4, 0, 0, 0, 0, 0]);
  head.writeUIntBE(payload.length, 0, 3);
  return Buffer.concat([head, payload]);
};

function read(socket: net.Socket, skip: number, log: string[], answered: () => void) {
  let input = Buffer.alloc(0);
  socket.on("error", () => {});
  socket.on("data", (data: Buffer) => {
    input = Buffer.concat([input, data]);
    if (input.length < skip) return;
    input = input.subarray(skip);
    skip = 0;
    while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
      const end = 9 + input.readUIntBE(0, 3);
      if (input[3] === 4 && input[4] === 1) log.push("taken");
      if (input[3] === 7) log.push(`goaway ${input.readUInt32BE(13)} "${input.toString("latin1", 17, end)}"`);
      if (input[3] === 7 || (input[3] === 4 && input[4] === 1)) answered();
      input = input.subarray(end);
    }
  });
}

async function run(side: string, most: any, ...entries: number[]) {
  const log: string[] = [];
  let answered = () => {};
  const options = most === undefined ? {} : { maxSettings: most };
  const failed = (error: any) => log.push(`error ${error.code} ${error.errno} ${error.message}`);
  let server: any;
  let peer: net.Socket;
  let client: http2.ClientHttp2Session | undefined;
  let closed: Promise<void>;
  const isOver = (session: any) => (closed = new Promise<void>((done) => session.on("close", () => done())));
  if (side === "server") {
    server = http2.createServer(options);
    server.on("session", (session: any) => {
      session.on("error", failed);
      isOver(session);
    });
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
    peer = net.connect(server.address().port, "127.0.0.1");
    read(peer, 0, log, () => answered());
    peer.write("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
  } else {
    server = net.createServer();
    const accepted = new Promise<net.Socket>((done) => server.on("connection", done));
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
    client = http2.connect(`http://127.0.0.1:${server.address().port}`, options);
    client.on("error", failed);
    isOver(client);
    peer = await accepted;
    read(peer, 24, log, () => answered());
  }
  for (const count of entries) {
    const answer = new Promise<void>((done) => (answered = done));
    peer.write(settings(count));
    await answer;
  }
  if (log.at(-1)!.startsWith("goaway")) await closed!;
  client?.destroy();
  peer.destroy();
  await new Promise<void>((done) => server.close(() => done()));
  const errors = log.filter((line) => line.startsWith("error"));
  console.log(side, most, entries.join(), log.filter((line) => !line.startsWith("error")).concat(errors).join("; "));
}

for (const side of ["server", "client"]) {
  await run(side, undefined, 0, 32, 33);
  await run(side, 5, 5, 6);
  await run(side, 40, 33, 40, 41);
  await run(side, -1, 1, 2);
  await run(side, NaN, 32, 33);
}
