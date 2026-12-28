// The keying material belongs to the connection: both ends agree on it, and no
// other connection has it.
import tls from "node:tls";
import https from "node:https";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixture));
const cert = readFileSync(new URL("localhost-cert.pem", fixture));
const label = "EXPORTER-perry";
const values = (socket: tls.TLSSocket): string[] => [
  socket.exportKeyingMaterial(32, label),
  socket.exportKeyingMaterial(32, label, Buffer.alloc(0)),
  socket.exportKeyingMaterial(32, label, Buffer.from("context")),
  socket.exportKeyingMaterial(32, label, new Uint8Array([1, 2, 3])),
  socket.exportKeyingMaterial(32, "EXPORTER-other"),
].map((value) => value.toString("hex"));
const code = (run: () => unknown): string => {
  try {
    run();
    return "no throw";
  } catch (error: any) {
    return `${error.name} ${error.code} ${error.message}`;
  }
};

async function connect(version: tls.SecureVersion): Promise<string[]> {
  let theirs: string[] = [];
  const server = tls.createServer({ key, cert, minVersion: version, maxVersion: version }, (socket) => {
    theirs = values(socket);
    socket.on("error", () => {});
    socket.end();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const ours = await new Promise<string[]>((done) => {
    const client = tls.connect({ host: "127.0.0.1", port: (server.address() as any).port, rejectUnauthorized: false });
    console.log("before the handshake:", code(() => client.exportKeyingMaterial(8, label)));
    let mine: string[] = [];
    client.on("secureConnect", () => {
      mine = values(client);
      console.log("reserved label:", code(() => client.exportKeyingMaterial(8, "key expansion")));
      console.log("long context:", code(() => client.exportKeyingMaterial(8, label, Buffer.alloc(70_000))));
      console.log("long value:", code(() => client.exportKeyingMaterial(20_000, label)));
    });
    client.resume();
    client.on("close", () => done(mine));
  });
  await new Promise<void>((done) => server.close(() => done()));
  console.log(version, "agree:", theirs.length === 5 && theirs.join() === ours.join());
  console.log(version, "without context as with an empty one:", ours[0] === ours[1]);
  console.log(version, "different:", new Set(ours).size);
  return ours;
}

async function request(): Promise<void> {
  let theirs = "";
  const server = https.createServer({ key, cert }, (request, response) => {
    theirs = (request.socket as tls.TLSSocket).exportKeyingMaterial(32, label).toString("hex");
    response.end();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const seen: string[] = [];
  for (let index = 0; index < 2; index++) {
    await new Promise<void>((done) => {
      const options = { host: "127.0.0.1", port: (server.address() as any).port, rejectUnauthorized: false, agent: false };
      https.get(options, (response) => {
        const ours = (response.socket as tls.TLSSocket).exportKeyingMaterial(32, label).toString("hex");
        console.log("https agree:", ours === theirs);
        seen.push(ours);
        response.resume();
        response.on("close", () => done());
      });
    });
  }
  console.log("https different:", seen[0] !== seen[1]);
  server.close();
}

for (const version of ["TLSv1.2", "TLSv1.3"] as const) {
  const [first, second] = [await connect(version), await connect(version)];
  console.log(version, "another connection:", first.every((value) => !second.includes(value)));
}
await request();
