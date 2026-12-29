import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import { createInterface } from "node:readline";
import tls from "node:tls";

// ALPNCallback chooses for a client that resumes its session as well, whatever
// it chose for the session before. The client is Node in both arms, which
// reports whether the session resumed.

const client = `
const tls = require("node:tls");
let session;
require("node:readline").createInterface({ input: process.stdin }).on("line", (line) => {
  const { fresh, ...options } = JSON.parse(line);
  if (fresh) session = undefined;
  const reused = [];
  const socket = tls.connect({ host: "127.0.0.1", servername: "a.test", rejectUnauthorized: false, ...options, session });
  // TLS 1.3 sends the session after the handshake.
  const finish = () => {
    if (!reused.length || !session || socket.destroyed) return;
    console.log(JSON.stringify([reused[0], socket.alpnProtocol]));
    socket.destroy();
  };
  socket.on("error", (error) => console.log(JSON.stringify([error.code])));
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
const servers: [string, (options: any) => any][] = [
  ["tls", (options) => tls.createServer(options)],
  ["https", (options) => https.createServer(options)],
  ["http2", (options) => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
for (const [label, create] of servers) {
  let choice = 0;
  const server = create({
    key: read("localhost-key"), cert: read("localhost-cert"),
    ALPNCallback: ({ protocols }: any) => protocols[choice],
  });
  server.on("secureConnection", (socket: any) => socket.on("error", () => {}));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const version of ["TLSv1.2", "TLSv1.3"]) {
    for (const [at, chosen] of [0, 0, 1].entries()) {
      choice = chosen;
      const [reused, protocol] = await connect({
        fresh: at === 0, port: server.address().port,
        ALPNProtocols: ["http/1.1", "http/1.0"], minVersion: version, maxVersion: version,
      });
      console.log(label, version, choice, reused, protocol);
    }
  }
  server.close();
}
child.stdin.end();
