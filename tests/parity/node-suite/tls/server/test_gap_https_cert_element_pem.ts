import https from "node:https";
import { readFileSync } from "node:fs";

// An element of a `cert` list is a string or a view. Its `pem` is never read,
// also when a getter returns another value on a later read.
const fixtures = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));
const seen = { pem: 0 };
function options() {
  let reads = 0;
  return {
    key,
    get cert(): any {
      reads++;
      return reads === 1 ? cert : [{ get pem() { seen.pem++; return cert; } }];
    },
  };
}
function attempt(name: string, run: () => void) {
  seen.pem = 0;
  try { run(); } catch {}
  console.log(name, "pem reads", seen.pem);
}
const server: any = https.createServer({ key, cert });
attempt("setSecureContext", () => server.setSecureContext(options()));
attempt("addContext", () => server.addContext("localhost", options()));
attempt("createServer", () => https.createServer(options()));
