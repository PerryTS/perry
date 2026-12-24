import https from "node:https";
import { readFileSync } from "node:fs";

const fixtures = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));
const server: any = https.createServer({ key, cert });
function attempt(name: string, run: () => void) {
  try {
    run();
    console.log(name, "accepted");
  } catch (e: any) {
    console.log(name, e.name, e.code);
  }
}
const keys: [string, any][] = [
  ["string", key.toString()], ["list", [key]], ["pem list", [{ pem: key }]],
  ["Uint8Array", new Uint8Array(key)], ["object", {}], ["number", 5], ["true", true],
  ["nested", [[key]]], ["ArrayBuffer", new Uint8Array(key).buffer],
];
for (const [name, value] of keys) {
  attempt("set " + name, () => server.setSecureContext({ key: value, cert }));
  attempt("create " + name, () => https.createServer({ key: value, cert }));
}
const timeouts: [string, any][] = [
  ["10", 10], ["0", 0], ["null", null], ["5.7", 5.7], ["-1", -1], ["text", "10"], ["1e12", 1e12],
  ["valueOf", { valueOf() { return 3; } }],
];
for (const [name, value] of timeouts) {
  attempt("timeout " + name, () => https.createServer({ key, cert, sessionTimeout: value }));
}
