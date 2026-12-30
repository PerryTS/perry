import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// The client goes on inside the call that answers: with TLS 1.2 ALPNCallback
// runs before SNICallback can throw or destroy the socket.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const log: string[] = [];
const cases: Record<string, (answer: any, socket: any) => void> = {
  "throws.test": (answer) => { answer(null); throw new Error("thrown"); },
  "destroys.test": (answer, socket) => { answer(null); socket.destroy(); },
  "twice.test": (answer) => { answer(null); answer(null); },
  "answers.test": (answer) => { answer(null); log.push("after the answer"); },
  "late.test": (answer) => { setTimeout(() => { answer(null); log.push("after the answer"); }, 5); },
};
const options: any = {
  key, cert: read("localhost-cert"),
  SNICallback(this: any, name: string, answer: any) { cases[name](answer, this); },
  ALPNCallback(this: any, { protocols }: any) {
    log.push(this.destroyed ? "ALPN of a destroyed socket" : "ALPN");
    return protocols[0];
  },
};
const servers: [string, () => any][] = [
  ["tls", () => tls.createServer(options)],
  ["https", () => https.createServer(options)],
  ["http2", () => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
for (const [label, create] of servers) {
  const server = create();
  let open = false;
  server.on("tlsClientError", (error: any) => log.push(`refused ${error?.message}`));
  server.on("secureConnection", (socket: any) => {
    open = true;
    socket.on("error", () => {});
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const maxVersion of ["TLSv1.2", "TLSv1.3"] as const) {
    for (const servername of Object.keys(cases)) {
      const client = tls.connect({
        host: "127.0.0.1", port: server.address().port, servername, maxVersion,
        rejectUnauthorized: false, ALPNProtocols: ["http/1.1"],
      });
      client.on("error", () => {});
      let ended = false;
      client.on("close", () => (ended = true));
      while (!open && !ended) await new Promise((done) => setTimeout(done, 5));
      await new Promise((done) => setTimeout(done, 20));
      if (open) log.push("open");
      open = false;
      client.destroy();
      console.log(label, maxVersion, servername, log.splice(0).join(", "));
    }
  }
  server.close();
}
