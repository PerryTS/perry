import https from "node:https";
import tls from "node:tls";
import { readFileSync } from "node:fs";

// fetch trusts the list that the program set, from the next connection on.
const fixtures = new URL("../tls/fixtures/", import.meta.url);
const read = (name: string) => readFileSync(new URL(name, fixtures), "utf8");
const own = read("localhost-cert.pem");
const other = read("cause-ca.pem");
const server = https.createServer({ key: read("localhost-key.pem"), cert: own }, (request, response) => {
  response.setHeader("connection", "close");
  response.end(request.url);
});
server.on("tlsClientError", () => {});
await new Promise<void>((resolve) => server.listen(0, resolve));
const origin = `https://localhost:${(server.address() as any).port}`;

async function get(name: string, path: string) {
  try {
    const response = await fetch(origin + path);
    console.log(name, response.status, await response.text());
  } catch (error: any) {
    console.log(name, error.name, error.cause?.code);
  }
}

// Node resumes the TLS session of a server it reached, so only the last step may
// succeed.
await get("built-in roots", "/1");
tls.setDefaultCACertificates([other]);
await get("another certificate", "/2");
tls.setDefaultCACertificates([]);
await get("no certificate", "/3");
tls.setDefaultCACertificates([other, own]);
await get("the certificate", "/4");
await get("the certificate", "/5");
server.close();
