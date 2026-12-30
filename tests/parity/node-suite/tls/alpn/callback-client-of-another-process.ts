import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// ALPNCallback chooses the protocol for a client of another process, on every
// secure server, and what it refuses does not connect.

const offers = ["first", "last", "key", "none", "other", "null", "throw", ""];
const port = Number(process.env.ALPN_PORT);
if (port) {
  for (const offer of offers) {
    for (const version of ["TLSv1.2", "TLSv1.3"] as const) {
      const result = await new Promise<string>((done) => {
        let served = "refused";
        const client = tls.connect({
          host: "127.0.0.1", port, servername: offer === "last" ? "" : "a.test", rejectUnauthorized: false,
          minVersion: version, maxVersion: version, ...(offer ? { ALPNProtocols: ["http/1.1", offer, "http/1.0"] } : {}),
        });
        client.on("secureConnect", () => {
          served = `${client.alpnProtocol} ${(client.getPeerCertificate() as any).subject?.CN}`;
          client.end("GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
        });
        client.on("data", () => {});
        client.on("error", () => {});
        client.on("close", () => done(served));
      });
      console.log(`client ${offer || "no protocol"} ${version}: ${result}`);
    }
  }
} else {
  const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
  const key = read("localhost-key");
  const other = { key, cert: read("api-local-cert") };
  const options = (log: string[]) => ({
    key,
    cert: read("localhost-cert"),
    SNICallback(name: string, answer: any) {
      log.push(`name ${name}`);
      setImmediate(() => answer(null));
    },
    ALPNCallback(this: any, given: any): any {
      log.push(`asked ${JSON.stringify(given)} ${this instanceof tls.TLSSocket}`);
      const offer = given.protocols[1];
      if (offer === "key") this.setKeyCert(other);
      if (offer === "first" || offer === "key") return given.protocols[0];
      if (offer === "last") return given.protocols[2];
      if (offer === "none") return undefined;
      if (offer === "other") return "h3";
      if (offer === "null") return null;
      throw Object.assign(new Error("thrown"), { code: "E_OWN" });
    },
  });
  const servers: [string, (log: string[]) => any][] = [
    ["tls", (log) => tls.createServer(options(log), (socket) => {
      log.push(`server speaks ${socket.alpnProtocol}`);
      socket.on("error", () => {});
      socket.end("done");
    })],
    ["https", (log) => https.createServer(options(log), (_, response) => response.end("done"))],
    ["http2", (log) => http2.createSecureServer({ ...options(log), allowHTTP1: true }, (_, response) => response.end("done"))],
  ];
  for (const [label, create] of servers) {
    const log: string[] = [];
    const server = create(log);
    server.on("tlsClientError", (error: any, socket: any) => {
      const text = error.message.includes("application protocol") ? "" : error.message;
      log.push(`tlsClientError ${error.code} ${text} ${socket.servername}`);
    });
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
    console.log(`# ${label}`);
    const child = spawn(process.execPath, [...process.execArgv, ...process.argv.slice(1)], {
      env: { ...process.env, ALPN_PORT: String(server.address().port) },
      stdio: ["ignore", "pipe", "inherit"],
    });
    let printed = "";
    child.stdout.on("data", (chunk) => (printed += chunk));
    await new Promise((done) => child.on("close", done));
    console.log(printed + log.join("\n"));
    server.close();
  }
  for (const [label, create] of [["tls", tls.createServer], ["https", https.createServer], ["http2", http2.createSecureServer]] as [string, any][]) {
    try {
      create({ key, cert: other.cert, ALPNCallback: () => "h2", ALPNProtocols: ["h2"] });
      console.log(label, "both accepted");
    } catch (error: any) {
      console.log(label, error.name, error.code, error.message);
    }
  }
}
