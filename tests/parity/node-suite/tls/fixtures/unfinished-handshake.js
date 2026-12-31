import { execFileSync } from "node:child_process";
import * as net from "node:net";
import * as tls from "node:tls";
import { readdirSync, readFileSync } from "node:fs";

const read = (name) => readFileSync(new URL(`./${name}.pem`, import.meta.url), "utf8");
const pair = { key: read("localhost-key"), cert: read("localhost-cert") };
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const listening = (server) =>
  new Promise((done) => server.listen(0, "127.0.0.1", () => done(server.address().port)));

const clientHello = () =>
  new Promise((done) => {
    const server = net.createServer((socket) =>
      socket.once("data", (bytes) => {
        socket.destroy();
        server.close(() => done(bytes));
      }));
    server.listen(0, "127.0.0.1", () =>
      tls.connect({ host: "127.0.0.1", port: server.address().port, servername: "localhost" })
        .on("error", () => {}));
  });

const leave = {
  ends: (client) => client.end(),
  "is destroyed": (client) => client.destroy(),
  stays: () => {},
};

const descriptors = () =>
  process.platform === "win32"
    ? Number(execFileSync("powershell", ["-NoProfile", "-Command", `(Get-Process -Id ${process.pid}).HandleCount`]))
    : readdirSync(process.platform === "darwin" ? "/dev/fd" : "/proc/self/fd").length;

// What a server does with the clients that never finish the handshake.
export async function unfinishedHandshakes(createServer) {
  const hello = await clientHello();
  const bytes = {
    nothing: Buffer.alloc(0),
    "one byte": hello.subarray(0, 1),
    "half a hello": hello.subarray(0, hello.length >> 1),
    "a hello": hello,
    "short text": Buffer.from("ab"),
    "an http request": Buffer.from("GET / HTTP/1.1\r\nHost: a\r\n\r\n"),
  };
  for (const [sent, data] of Object.entries(bytes)) {
    for (const [name, go] of Object.entries(leave)) {
      const server = createServer({ ...pair, handshakeTimeout: name === "stays" ? 150 : 5000 });
      const refused = new Promise((done) =>
        server.on("tlsClientError", (error, socket) => {
          // A tls server of Node leaves the socket of a slow client to its listener.
          socket.destroy();
          done(`${error.code} ${error.code.startsWith("ERR_SSL") ? "" : error.message}`);
        }));
      const port = await listening(server);
      const client = net.connect(port, "127.0.0.1");
      client.on("error", () => {});
      client.resume();
      const closed = new Promise((done) => client.on("close", done));
      client.on("connect", () => {
        if (data.length) client.write(data);
        setTimeout(go, 20, client);
      });
      const what = await refused;
      await closed;
      // It ends when no connection is left.
      await new Promise((done) => server.close(done));
      console.log(`${sent}, then ${name}: ${what}, closed`);
    }
  }

  // Their descriptors are given back.
  const server = createServer(pair);
  let refused = 0;
  server.on("tlsClientError", () => refused++);
  const port = await listening(server);
  const round = async (clients) => {
    for (let left = clients; left > 0; left -= 20) {
      await Promise.all(Array.from({ length: 20 }, (_, index) =>
        new Promise((done) => {
          const client = net.connect(port, "127.0.0.1", () => {
            client.write(hello.subarray(0, index * 20));
            client.end();
          });
          client.on("error", () => {});
          client.on("close", done);
          client.resume();
        })));
    }
  };
  const settled = async (expected, most) => {
    const limit = Date.now() + 5000;
    while (Date.now() < limit && (refused < expected || descriptors() > most)) {
      await sleep(10);
    }
    return descriptors();
  };
  await round(20);
  const before = await settled(20, 0);
  await round(400);
  const after = await settled(420, before);
  console.log("refused", refused, "descriptors stay", after - before < 10);
  await new Promise((done) => server.close(done));

  // One who takes longer than the timeout after the handshake is not touched.
  const patient = createServer({ ...pair, handshakeTimeout: 200 });
  patient.on("tlsClientError", (error) => console.log("not expected", error.code));
  const late = tls.connect({
    host: "127.0.0.1", port: await listening(patient), rejectUnauthorized: false,
    ALPNProtocols: ["h2", "http/1.1"],
  });
  let ended = false;
  late.on("close", () => { ended = true; });
  late.on("error", (error) => console.log("not expected", error.code));
  await new Promise((done) => late.on("secureConnect", done));
  await sleep(500);
  console.log("a finished handshake stays:", !ended);
  late.destroy();
  await new Promise((done) => patient.close(done));

  for (const handshakeTimeout of [0, null, NaN, -1, "5", {}]) {
    try {
      createServer({ ...pair, handshakeTimeout });
      console.log(handshakeTimeout, "starts");
    } catch (error) {
      console.log(handshakeTimeout, error.name, error.code);
    }
  }
}
