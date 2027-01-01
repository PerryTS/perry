import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";

// A secure server tells of a client after its session, also of one that speaks
// HTTP/1.1.
const fixture = (name: string) => readFileSync(new URL(`../../tls/fixtures/${name}`, import.meta.url));
const server = http2.createSecureServer(
  { key: fixture("localhost-key.pem"), cert: fixture("localhost-cert.pem"), allowHTTP1: true },
  (_, response) => {
    response.end("x");
  },
);
const order: string[] = [];
let ofSession: unknown;
server.on("secureConnection", (socket) => {
  order.push(`secureConnection ${socket.alpnProtocol} ${socket.encrypted} ${socket.authorized} ${socket.destroyed}`);
  order.push(`own socket ${ofSession === undefined || typeof ofSession === "object"}`);
});
server.once("secureConnection", () => order.push("once"));
server.on("session", (session) => {
  ofSession = session.socket;
  order.push("session");
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const port = (server.address() as any).port;
for (let i = 0; i < 2; i++) {
  const client = http2.connect(`https://127.0.0.1:${port}`, { rejectUnauthorized: false });
  const request = client.request({ ":path": "/" });
  request.resume();
  await new Promise<void>((done) => request.on("close", () => done()));
  await new Promise<void>((done) => client.close(() => done()));
  console.log(order.splice(0).join(", "));
}
await new Promise<void>((done) => {
  https.get({ host: "127.0.0.1", port, rejectUnauthorized: false, agent: false, ALPNProtocols: ["http/1.1"] }, (response) => {
    response.resume();
    response.on("close", () => done());
  });
});
console.log(order.splice(0).join(", "));

// The session alone is enough to hear of it.
server.removeAllListeners("session");
const client = http2.connect(`https://127.0.0.1:${port}`, { rejectUnauthorized: false });
await new Promise<void>((done) => client.on("connect", () => done()));
for (let tries = 0; tries < 200 && order.length === 0; tries++) await new Promise((done) => setTimeout(done, 5));
await new Promise<void>((done) => client.close(() => done()));
console.log(order.join(", "));
server.close();
