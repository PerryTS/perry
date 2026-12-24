import http2 from "node:http2";
import tls from "node:tls";
import { readFileSync } from "node:fs";

// Only the literal `false` of the options' own turns the check off.
const fixtures = new URL("../fixtures/", import.meta.url);
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const server = http2.createSecureServer({ key, cert });
server.on("sessionError", () => {});
server.on("tlsClientError", () => {});
await new Promise<void>((resolve) => server.listen(0, resolve));
const port = (server.address() as any).port;

const values: any[] = [undefined, null, 0, 1, NaN, "", "false", {}, true, false];
const options: [string, any][] = values.map((rejectUnauthorized) => [
  typeof rejectUnauthorized === "string" ? `"${rejectUnauthorized}"` : String(rejectUnauthorized),
  { rejectUnauthorized },
]);
options.push(["inherited false", Object.create({ rejectUnauthorized: false })]);
let reads = 0;
options.push([
  "getter",
  {
    get rejectUnauthorized() {
      reads++;
      return false;
    },
  },
]);

for (const [name, given] of options) {
  const overHttp2 = await new Promise((resolve) => {
    const session = http2.connect(`https://localhost:${port}`, given);
    session.on("connect", () => {
      session.close();
      resolve("connects");
    });
    session.on("error", (error: any) => resolve(error.code));
  });
  const first = reads;
  reads = 0;
  const overTls = await new Promise((resolve) => {
    const read = Object.getOwnPropertyDescriptor(given, "rejectUnauthorized");
    const merged = Object.create(Object.getPrototypeOf(given), read ? { rejectUnauthorized: read } : {});
    const socket = tls.connect(Object.assign(merged, { host: "localhost", port }));
    socket.on("secureConnect", () => {
      resolve(`connects ${socket.authorized}`);
      socket.destroy();
    });
    socket.on("error", (error: any) => resolve(error.code));
  });
  console.log(name, "|", overHttp2, "|", overTls, "|", first, reads);
  reads = 0;
}
process.exit(0);
