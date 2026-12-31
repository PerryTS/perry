import http2 from "node:http2";
import net from "node:net";

// A session that ends its socket closes after the socket's own 'close'
// listeners; one whose socket broke closes before them.
const preface = Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
const settings = Buffer.from([0, 0, 0, 4, 0, 0, 0, 0, 0]);
const emptyPing = Buffer.from([0, 0, 0, 6, 0, 0, 0, 0, 0]);

const peers: Record<string, (client: net.Socket) => void> = {
  "HTTP/1 bytes": (client) => client.write("GET / HTTP/1.1\r\nhost: a\r\n\r\n"),
  "a bad frame": (client) => client.write(Buffer.concat([preface, settings, emptyPing])),
  "a plain end": (client) => {
    client.write(Buffer.concat([preface, settings]));
    setTimeout(() => client.end(), 50);
  },
  "a reset": (client) => {
    client.write(Buffer.concat([preface, settings]));
    setTimeout(() => client.resetAndDestroy(), 50);
  },
};

for (const [name, act] of Object.entries(peers)) {
  console.log(`-- ${name}`);
  const server = http2.createServer();
  server.on("connection", (socket) => {
    socket.on("error", (error: any) => console.log("socket error", error.code));
    socket.on("close", (hadError) => console.log("socket close", hadError));
  });
  server.on("sessionError", (error: any) => console.log("sessionError", error.code));
  const closed = new Promise<void>((done) => {
    server.on("session", (session) => {
      session.on("error", (error: any) => console.log("session error", error.code));
      session.on("close", () => {
        console.log("session close");
        setTimeout(done, 20);
      });
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const client = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1", () => act(client));
  client.on("error", () => {});
  client.resume();
  await closed;
  client.destroy();
  await new Promise((done) => server.close(done));
}
