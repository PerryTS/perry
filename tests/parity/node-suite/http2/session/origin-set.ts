// `origins` of a secure server announces what it answers for; a client keeps
// that in `session.originSet`, up to `maxOriginSetSize`, and a 421 takes the
// origin of its request out.
import * as http2 from "node:http2";
import { readFileSync } from "node:fs";

const fixtures = "tests/parity/node-suite/tls/fixtures";
const key = readFileSync(`${fixtures}/localhost-key.pem`);
const cert = readFileSync(`${fixtures}/localhost-cert.pem`);
const origins = ["https://first.example/path", new URL("https://Second.example:443/")];

async function run(host: string, serverOptions: object, options: object) {
  const server = http2.createSecureServer({ key, cert, ...serverOptions });
  const port = () => (server.address() as any).port;
  const text = (set: unknown) => String(JSON.stringify(set)).replace(/:\d+"/g, ':PORT"');
  let serverSet = "";
  server.on("session", (session: any) => { serverSet = text(session.originSet); });
  server.on("sessionError", () => {});
  server.on("stream", (stream: any) => {
    stream.on("error", () => {});
    stream.respond({ ":status": stream.session === undefined ? 500 : 421 });
    stream.end();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const client: any = http2.connect(`https://${host}:${port()}`, { rejectUnauthorized: false, ...options });
  console.log(host, JSON.stringify(options), client.originSet);
  client.on("connect", () => console.log("connect", text(client.originSet), client.socket.servername));
  client.on("origin", (names: string[]) => console.log("origin", names, text(client.originSet)));
  client.on("error", (error: any) => console.log("error", error.code, error.message));
  await new Promise<void>((done) => client.once("connect", () => done()));
  const request = client.request({ ":authority": "first.example" });
  request.on("error", (error: any) => console.log("request", error.code));
  request.on("response", () => console.log("after 421", text(client.originSet)));
  request.resume();
  await new Promise<void>((done) => request.on("close", () => done()));
  const closed = new Promise<void>((done) => client.on("close", () => done()));
  if (client.closed || client.destroyed) console.log("lost");
  else client.close();
  await closed;
  await new Promise<void>((done) => server.close(() => done()));
  console.log("end", client.originSet, serverSet);
}

await run("localhost", { origins }, {});
await run("127.0.0.1", { origins }, {});
await run("127.0.0.1", { origins }, { servername: "localhost" });
await run("localhost", { origins: "https://no.list" }, {});
await run("localhost", { origins: [] }, {});
await run("localhost", { origins }, { maxOriginSetSize: 2 });
for (const maxOriginSetSize of [-1, NaN, "2", null, 1.5]) {
  try {
    const client = http2.connect("http://127.0.0.1:1", { maxOriginSetSize } as any);
    client.on("error", () => {});
    client.destroy();
    console.log("taken", maxOriginSetSize, client.originSet);
  } catch (error: any) {
    console.log(error.name, error.code, error.message);
  }
}
