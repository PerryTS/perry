import https from "node:https";
import { readFileSync } from "node:fs";

const fixtures = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));
const seen = { count: 1 };
const material: any = { toJSON() { seen.count = 2; return key.toString(); } };
const server: any = https.createServer({ key, cert });
try {
  server.setSecureContext({ key: material, cert });
  console.log("accepted");
} catch (e: any) {
  console.log(e.name, e.code);
}
console.log("setSecureContext", seen.count);
try {
  https.createServer({ key: material, cert });
  console.log("accepted");
} catch (e: any) {
  console.log(e.name, e.code);
}
console.log("createServer", seen.count);
