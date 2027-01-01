import { readFileSync } from "node:fs";
import http2 from "node:http2";
import net from "node:net";
import tls from "node:tls";

// A peer that sends many pings and reads their acknowledgements late, but does
// read them, keeps its session: on a server with and without TLS, and on a client.
const frame = (type: number, flags: number, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  return Buffer.concat([head, payload]);
};
const settings = frame(4, 0);
const first = Buffer.concat([settings, frame(4, 1)]);
const preface = Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
const BATCH = 500;
// The SETTINGS behind the pings tell when the session has read them.
const batch = Buffer.concat([...Array(BATCH).fill(frame(6, 0, Buffer.alloc(8))), settings]);
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
const fixture = (name: string) => readFileSync(new URL(`../../tls/fixtures/${name}.pem`, import.meta.url), "utf8");

// Six rounds of 8000 pings. In each the peer stops reading, sends, then reads
// everything. A batch follows the one before once the session has read that.
async function peer(name: string, socket: net.Socket, opening: Buffer, session: () => any) {
  let acks = 0;
  let input = Buffer.alloc(0);
  let skip = opening === first ? preface.length : 0;
  socket.on("data", (data: Buffer) => {
    input = Buffer.concat([input, data]);
    if (input.length < skip) return;
    let at = skip;
    skip = 0;
    while (input.length - at >= 9 && input.length - at >= 9 + input.readUIntBE(at, 3)) {
      if (input[at + 3] === 6 && input[at + 4] === 1) acks++;
      at += 9 + input.readUIntBE(at, 3);
    }
    input = input.subarray(at);
  });
  socket.on("error", (error: any) => console.log(name, "peer", error.code));
  socket.setNoDelay(true);
  socket.write(opening);
  while (!session()) await wait(2);
  let failed = "no";
  session().on("error", (error: any) => (failed = error.message));
  let read = 0;
  session().on("remoteSettings", () => read++);
  await wait(20);
  const rounds: number[] = [];
  for (let round = 1; round <= 6 && !socket.destroyed; round++) {
    socket.pause();
    for (let i = 0; i < 16 && !socket.destroyed; i++) {
      const before = read;
      socket.write(batch);
      while (!socket.destroyed && read === before) await wait(1);
    }
    socket.resume();
    for (let i = 0; i < 4000 && acks < round * 16 * BATCH && !socket.destroyed; i++) await wait(2);
    rounds.push(acks);
  }
  console.log(name, "acknowledged", rounds.join(), "failed", failed, "destroyed", session().destroyed);
  socket.destroy();
}

async function ofServer(name: string, server: any, connect: (port: number) => net.Socket) {
  let session: any;
  server.on("session", (opened: any) => (session = opened));
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
  await peer(name, connect(server.address().port), Buffer.concat([preface, first]), () => session);
  await new Promise<void>((done) => server.close(() => done()));
}

await ofServer("server", http2.createServer(), (port) => net.connect(port, "127.0.0.1"));
await ofServer(
  "secure server",
  http2.createSecureServer({ key: fixture("localhost-key"), cert: fixture("localhost-cert") }),
  (port) => tls.connect({ port, host: "127.0.0.1", ALPNProtocols: ["h2"], rejectUnauthorized: false }),
);

let client: any;
const server = net.createServer();
const done = new Promise<void>((done) => {
  server.on("connection", async (socket) => {
    await peer("client", socket, first, () => client);
    done();
  });
});
await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
client = http2.connect(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}`);
await done;
client.destroy();
server.close();
