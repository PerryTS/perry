import https from "node:https";
import { readFileSync } from "node:fs";

const fixtures = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));
const seen = { count: 1 };
const server: any = https.createServer({ key, cert });
server.addContext("localhost", { key, cert, get requestCert() { seen.count = 2; return false; } });
console.log("requestCert", seen.count);
