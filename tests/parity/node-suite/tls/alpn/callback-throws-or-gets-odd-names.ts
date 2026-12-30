import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// Whatever an ALPNCallback, or the text of its answer, throws refuses the
// client, a falsy value as a client that hung up. The names it gets are ASCII,
// without the highest bit, and one of them selects the protocol whose bytes the
// client sent.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const log: string[] = [];
const thrown: Record<string, unknown> = {
  "undefined.test": undefined, "null.test": null, "zero.test": 0, "empty.test": "",
  "text.test": "text", "error.test": new Error("thrown"),
};
const options = {
  key: read("localhost-key"), cert: read("localhost-cert"),
  ALPNCallback({ servername, protocols }: any) {
    if (servername in thrown) throw thrown[servername];
    if (servername === "answer.test") return { toString() { throw new Error("no text"); } };
    log.push(JSON.stringify(protocols));
    return protocols[servername === "first.test" ? 0 : 1];
  },
};
const servers: [string, () => any][] = [
  ["tls", () => tls.createServer(options)],
  ["https", () => https.createServer(options)],
  ["http2", () => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
for (const [label, create] of servers) {
  const server = create();
  let ended = () => {};
  let throws = true;
  server.on("tlsClientError", (error: any) => {
    // A client that was served hangs up as soon as it is.
    if (!throws) return;
    log.push(`tlsClientError ${error?.code} ${error?.message ?? error}`);
    ended();
  });
  server.on("unknownProtocol", (socket: any) => socket.destroy());
  server.on("secureConnection", (socket: any) => socket.on("error", () => {}));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const connect = (servername: string, ALPNProtocols: any) => tls.connect({
    host: "127.0.0.1", port: server.address().port, servername, rejectUnauthorized: false,
    ALPNProtocols,
  });
  for (const servername of [...Object.keys(thrown), "answer.test"]) {
    const refused = new Promise<void>((done) => (ended = done));
    const client = connect(servername, ["http/1.1"]);
    client.on("error", () => {});
    await Promise.all([refused, new Promise((done) => client.on("close", done))]);
    console.log(label, servername, log.splice(0).join(", "));
  }
  throws = false;
  for (const servername of ["first.test", "second.test"]) {
    const client = connect(servername, Buffer.from([1, 0xff, 2, 0xfe, 0xfe]));
    client.on("error", () => {});
    await new Promise((done) => client.on("secureConnect", done));
    // Its length tells which one was chosen; how a client decodes it is not the point.
    const spoken = String(client.alpnProtocol).length;
    client.destroy();
    console.log(label, servername, log.splice(0).join(", "), spoken);
  }
  server.close();
}
