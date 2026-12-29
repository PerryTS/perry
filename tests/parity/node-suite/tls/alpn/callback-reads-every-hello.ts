import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import net from "node:net";
import tls from "node:tls";

// ALPNCallback is asked whatever records the ClientHello comes in, and
// destroying its socket refuses the client.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const log: string[] = [];
const options = {
  key: read("localhost-key"),
  cert: read("localhost-cert"),
  ALPNCallback(this: any, { servername, protocols }: any) {
    log.push(`asked ${servername} ${protocols.length} ${this.destroyed}`);
    if (servername === "destroy.test") this.destroy();
    if (servername === "throw.test") throw Object.assign(new Error("thrown"), { code: "E_OWN" });
    if (servername === "none.test") return undefined;
    return protocols.at(servername === "second.test" ? 1 : 0);
  },
};
const servers: [string, () => any][] = [
  ["tls", () => tls.createServer(options)],
  ["https", () => https.createServer(options)],
  ["http2", () => http2.createSecureServer({ ...options, allowHTTP1: true })],
];

/** Forwards to `port`, with the ClientHello in records of one byte. */
const cutter = (port: number) => net.createServer((client) => {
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
    const records = Buffer.alloc(whole.length * 6);
    whole.forEach((byte, i) => records.set([22, 3, 1, 0, 1, byte], i * 6));
    server.write(records);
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
  server.on("tlsClientError", (error: any, socket: any) => {
    // Only a `tls` server of Perry reports a socket that was destroyed without an error.
    if (label !== "tls" && error.code === "ECONNRESET") return;
    log.push(`refused ${error.code} ${socket.servername}`);
  });
  const port = await listen(server);
  const proxy = cutter(port);
  const through = await listen(proxy);
  for (const servername of ["first.test", "second.test", "destroy.test", "throw.test", "none.test"]) {
    for (const version of ["TLSv1.2", "TLSv1.3"] as const) {
      for (const more of [0, 60]) {
        const others = Array.from({ length: more }, (_, i) => String(i).padEnd(250, "x"));
        const client = tls.connect({
          host: "127.0.0.1", port: more ? through : port, servername, rejectUnauthorized: false,
          minVersion: version, maxVersion: version, ALPNProtocols: ["http/1.1", "other", ...others],
        });
        const result = await new Promise((done) => {
          client.on("secureConnect", () => done(`speaks ${client.alpnProtocol}`));
          client.on("error", () => done("dropped"));
        });
        await new Promise((done) => setTimeout(done, 30));
        client.destroy();
        console.log(label, servername, version, more, result, log.splice(0).join(", "));
      }
    }
  }
  proxy.close();
  server.close();
}
