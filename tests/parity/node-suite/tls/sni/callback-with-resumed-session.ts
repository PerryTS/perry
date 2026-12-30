import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import { createInterface } from "node:readline";
import tls from "node:tls";

// A client resumes its session with a server whose SNICallback answers another
// context for the same name. The new context did not see the certificate of the
// client, so a resumed client that the first one did not trust stays untrusted.
// The client is Node in both arms, which reports whether the session resumed.

const client = `
const tls = require("node:tls");
let session, current;
require("node:readline").createInterface({ input: process.stdin }).on("line", (line) => {
  const { fresh, close, ...options } = JSON.parse(line);
  if (close) return current.destroy();
  if (fresh) session = undefined;
  const reused = [];
  const socket = current = tls.connect({ host: "127.0.0.1", servername: "a.test", rejectUnauthorized: false, ...options, session });
  // TLS 1.3 sends the session after the handshake.
  const finish = () => {
    if (reused.length === 1 && session) console.log(JSON.stringify([reused.pop()]));
  };
  socket.on("error", () => {});
  socket.on("session", (it) => { session = it; finish(); });
  socket.on("secureConnect", () => { reused.push(socket.isSessionReused()); finish(); });
});
`;
const child = spawn("node", ["-e", client], { stdio: ["pipe", "pipe", "inherit"] });
let answered: (result: any[]) => void;
createInterface({ input: child.stdout }).on("line", (line) => answered(JSON.parse(line)));
const connect = (options: object) =>
  new Promise<any[]>((done) => {
    answered = done;
    child.stdin.write(JSON.stringify(options) + "\n");
  });

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url), "utf8");
const key = read("localhost-key");
const cert = read("localhost-cert");
const trusting = (ca: string) => tls.createSecureContext({ key, cert, ca: read(ca) });
const servers: [string, (options: any) => any][] = [
  ["tls", (options) => tls.createServer(options)],
  ["https", (options) => https.createServer(options)],
  ["http2", (options) => http2.createSecureServer(options)],
];
for (const [label, create] of servers) {
  let ca = "";
  const server = create({
    key, cert, requestCert: true, rejectUnauthorized: false,
    SNICallback: (_: string, answer: any) => answer(null, trusting(ca)),
  });
  let judged: (authorized: boolean) => void;
  server.on(label === "http2" ? "session" : "secureConnection", (it: any) => {
    it.on("error", () => {});
    judged((label === "http2" ? it.socket : it).authorized);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const version of ["TLSv1.2", "TLSv1.3"]) {
    const visit = async (by: string, fresh = false) => {
      ca = by;
      const verdict = new Promise<boolean>((done) => (judged = done));
      const [reused] = await connect({
        fresh, port: server.address().port, key, cert: read("trust-leaf-ca"),
        ALPNProtocols: [label === "http2" ? "h2" : "http/1.1"], minVersion: version, maxVersion: version,
      });
      const authorized = await verdict;
      child.stdin.write('{"close":true}\n');
      return { reused, authorized };
    };
    const first = await visit("cause-ca", true);
    console.log(label, version, "first", first.reused, first.authorized);
    const same = await visit("cause-ca");
    console.log(label, version, "a context with the same ca", same.reused, same.authorized);
    const other = await visit("trust-ca");
    console.log(label, version, "resumed and trusted by another", other.reused && other.authorized);
  }
  server.close();
}
child.stdin.end();
