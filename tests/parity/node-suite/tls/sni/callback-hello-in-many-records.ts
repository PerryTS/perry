import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import net from "node:net";
import tls from "node:tls";

// SNICallback is asked, and its context judges the client, whatever records the
// ClientHello comes in.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const cert = read("localhost-cert");
const chosen = tls.createSecureContext({ key, cert, ca: read("trust-ca") });
const log: string[] = [];
const options = {
  key, cert, ca: read("cause-ca"), requestCert: true,
  SNICallback: (name: string, answer: any) => {
    log.push(`asked ${name}`);
    answer(null, chosen);
  },
};
const servers: [string, () => any][] = [
  ["tls", () => tls.createServer(options)],
  ["https", () => https.createServer(options)],
  ["http2", () => http2.createSecureServer({ ...options, allowHTTP1: true })],
];

/** Forwards to `port`, with the ClientHello in records of `size` bytes. */
const cutter = (port: number, size: number) => net.createServer((client) => {
  const server = net.connect(port, "127.0.0.1");
  let sent = Buffer.alloc(0);
  let cut = false;
  client.on("data", (chunk: Buffer) => {
    if (cut) return void server.write(chunk);
    sent = Buffer.concat([sent, chunk]);
    const hello: Buffer[] = [];
    let at = 0;
    while (sent.length >= at + 5 && sent.length >= at + 5 + sent.readUInt16BE(at + 3)) {
      const end = at + 5 + sent.readUInt16BE(at + 3);
      hello.push(sent.subarray(at + 5, end));
      at = end;
    }
    const whole = Buffer.concat(hello);
    if (whole.length < 4 || whole.length < 4 + whole.readUIntBE(1, 3)) return;
    cut = true;
    const records: Buffer[] = [];
    for (let i = 0; i < whole.length; i += size) {
      const part = whole.subarray(i, i + size);
      records.push(Buffer.from([22, 3, 1, part.length >> 8, part.length & 255]), part);
    }
    server.write(Buffer.concat(records));
  });
  server.on("data", (chunk) => client.write(chunk));
  for (const [one, other] of [[client, server], [server, client]]) {
    one.on("error", () => {});
    one.on("close", () => other.destroy());
  }
});
const listen = (server: any) => new Promise<number>((done) => {
  server.listen(0, "127.0.0.1", () => done(server.address().port));
});

for (const [label, create] of servers) {
  const server = create();
  let judged: () => void;
  const say = (text: string) => {
    log.push(text);
    judged();
  };
  server.on("tlsClientError", (_: any, socket: any) => say(`refused ${socket.authorizationError} ${socket.servername}`));
  server.on(label === "http2" ? "session" : "secureConnection", (it: any) => say(`authorized ${(label === "http2" ? it.socket : it).authorized}`));
  const port = await listen(server);
  for (const size of [4000, 1]) {
    const proxy = cutter(port, size);
    const through = await listen(proxy);
    for (const version of ["TLSv1.2", "TLSv1.3"] as const) {
      for (const name of ["trust-leaf-cn-only", "cause-leaf"]) {
        const first = label === "http2" ? "h2" : "http/1.1";
        const more = Array.from({ length: 60 }, (_, i) => String(i).padEnd(250, "x"));
        const done = new Promise<void>((resolve) => (judged = resolve));
        const client = tls.connect({
          key, cert: read(name), host: "127.0.0.1", port: through, servername: "a.test",
          rejectUnauthorized: false, minVersion: version, maxVersion: version,
          ALPNProtocols: [first, ...more],
        });
        client.on("error", () => {});
        await done;
        client.destroy();
        console.log(label, size, version, name, log.splice(0).join(", "));
      }
    }
    proxy.close();
  }
  server.close();
}
