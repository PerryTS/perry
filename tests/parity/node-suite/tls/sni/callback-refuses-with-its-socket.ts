import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// `this` of SNICallback is the socket of the client: ending it before the answer
// refuses the client, and what it was given stays with it.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const cert = read("localhost-cert");
const context = tls.createSecureContext({ key, cert });
const log: string[] = [];
const failure = (code: string) => Object.assign(new Error(code.toLowerCase()), { code });
const thrown = failure("ETHROWN");
const given = failure("EGIVEN");
const actions: Record<string, (socket: any, answer: any) => void> = {
  "destroy.test": (socket) => socket.destroy(),
  "destroy-answer.test": (socket, answer) => {
    socket.destroy();
    answer(null, context);
  },
  "destroy-later.test": (socket, answer) => {
    setTimeout(() => {
      socket.destroy();
      answer(null, context);
    }, 5);
  },
  "destroy-error.test": (socket) => socket.destroy(given),
  "end.test": (socket, answer) => {
    socket.end();
    answer(null, context);
  },
  "error.test": (_, answer) => answer(given),
  "throw.test": () => {
    throw thrown;
  },
  "answer-throw.test": (_, answer) => {
    answer(null, context);
    throw thrown;
  },
  "listen.test": (socket, answer) => {
    socket.on("close", (failed: boolean) => log.push(`close ${failed}`));
    socket.on("error", (error: any) => log.push(`error ${error === given}`));
    answer(given);
  },
  "keep.test": (socket, answer) => {
    socket.mark = 7;
    answer(null, context);
  },
};
const options = {
  key, cert, requestCert: true, rejectUnauthorized: false,
  SNICallback(this: any, name: string, answer: any) {
    log.push(`asked ${this.destroyed}`);
    actions[name](this, answer);
    if (name !== "end.test") log.push(`left ${this.destroyed}`);
  },
};
const servers: [string, () => any][] = [
  ["tls", () => tls.createServer(options)],
  ["https", () => https.createServer(options)],
  ["http2", () => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
for (const [label, create] of servers) {
  const server = create();
  server.on("tlsClientError", (error: any, socket: any) => {
    // Only a `tls` server of Perry reports a socket that was destroyed without an error.
    if (label !== "tls" && error.code === "ECONNRESET") return;
    const same = error === given || error === thrown;
    log.push(`refused ${error.code} ${same} ${socket.servername} ${socket.destroyed}`);
  });
  if (label !== "http2") server.on("secureConnection", (socket: any) => log.push(`secure ${socket.mark}`));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const servername of Object.keys(actions)) {
    // In TLS 1.2 a client is secure only once the server is.
    const client = tls.connect({
      host: "127.0.0.1", port: server.address().port, servername, maxVersion: "TLSv1.2",
      rejectUnauthorized: false, ALPNProtocols: ["http/1.1"],
    });
    const result = await new Promise((done) => {
      client.on("secureConnect", () => done("connected"));
      client.on("error", () => done("dropped"));
    });
    log.push(`client ${result}`);
    await new Promise((done) => setTimeout(done, 30));
    client.destroy();
    console.log(label, servername, log.splice(0).sort().join(", "));
  }
  await new Promise<void>((done) => server.close(() => done()));
}

// What the callback writes leaves once the client is secure.
const server = tls.createServer({
  key, cert,
  SNICallback(this: any, _: string, answer: any) {
    this.write("early ", () => log.push("sent"));
    this.on("data", (chunk: Buffer) => log.push(`got ${chunk}`));
    answer(null, context);
  },
}, (socket) => socket.on("end", () => socket.end("late")));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const client = tls.connect({
  host: "127.0.0.1", port: (server.address() as any).port, servername: "write.test", rejectUnauthorized: false,
});
let received = "";
client.on("data", (chunk) => (received += chunk));
client.end("hello");
await new Promise((done) => client.on("close", done));
console.log(received, log.join(", "));
server.close();
