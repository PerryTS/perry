// The socket of a session has a timeout of its own, apart from the one of the
// session. It is what ends a closed session whose client never ends.
import * as http2 from "node:http2";
import * as net from "node:net";
import { CERT, KEY } from "../../async_hooks/providers/fixtures/tls-credentials.js";

const frame = (type: number, flags: number, stream: number, body = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(body.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(stream, 5);
  return Buffer.concat([head, body]);
};
const request = Buffer.concat([Buffer.from([0x82, 0x86, 0x84, 0x41, 6]), Buffer.from("a.test")]);
const start = Buffer.concat([
  Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"), frame(4, 0, 0), frame(4, 1, 0), frame(1, 5, 1, request),
]);

type Setup = { server?: number; session?: number; socket?: number; destroys?: boolean };

async function silentPeer(name: string, closes: boolean, setup: Setup) {
  const log = (text: string) => console.log(`${name}: ${text}`);
  // Which of the two closes first when the client leaves changes from run to run in Node.
  const logClose = (text: string) => { if (closes) log(text); };
  const server = http2.createServer();
  if (setup.server) server.setTimeout(setup.server, () => log("server timeout"));
  let end = () => {};
  const gone = new Promise<string>((done) => { end = () => done("gone"); });
  server.on("connection", (socket: net.Socket) => {
    if (setup.socket) {
      socket.setTimeout(setup.socket, () => {
        log("socket timeout");
        if (setup.destroys) socket.destroy();
      });
    }
    socket.on("close", () => { logClose("socket close"); end(); });
  });
  server.on("session", (session) => {
    if (setup.session) session.setTimeout(setup.session, () => log("session timeout"));
    session.on("close", () => logClose("session close"));
  });
  server.on("stream", (stream) => {
    stream.respond();
    stream.end("last");
    if (closes) stream.session!.close();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const { port } = server.address() as net.AddressInfo;
  const peer = net.connect({ port, host: "127.0.0.1", allowHalfOpen: true });
  peer.on("error", () => {});
  peer.resume();
  peer.write(start);
  log(await Promise.race([gone, new Promise<string>((done) => setTimeout(() => done("kept"), 700))]));
  const closed = new Promise((done) => server.close(done));
  peer.destroy();
  await closed;
}

await silentPeer("closed, socket destroys", true, { socket: 150, destroys: true });
await silentPeer("closed, socket only hears", true, { socket: 150 });
await silentPeer("closed, session and server", true, { session: 150, server: 200 });
await silentPeer("closed, no timeout", true, {});
await silentPeer("open, socket only hears", false, { socket: 150 });
await silentPeer("open, all three", false, { socket: 100, session: 400, server: 250 });

// Set before the handshake, it goes on after it.
const secure = http2.createSecureServer({ key: KEY, cert: CERT });
secure.on("connection", (socket) => socket.setTimeout(200, () => console.log("secure: timeout")));
secure.listen(0, "127.0.0.1", () => {
  const { port } = secure.address() as net.AddressInfo;
  const client = http2.connect(`https://127.0.0.1:${port}`, { rejectUnauthorized: false });
  setTimeout(() => { client.close(); secure.close(() => console.log("secure: closed")); }, 700);
});
