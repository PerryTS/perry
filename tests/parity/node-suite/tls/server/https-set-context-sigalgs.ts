import https from "node:https";
import { readFileSync } from "node:fs";

const fixtures = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));
const seen = { count: 1 };
const server: any = https.createServer({ key, cert });
server.setSecureContext({ key, cert, get sigalgs() { seen.count = 2; return undefined; } });
console.log("sigalgs", seen.count);
