import https from "node:https";
import http2 from "node:http2";
import tls from "node:tls";

// How often a server reads the callbacks: a getter can throw at any read.

const makers: [string, (options: any) => any][] = [
  ["tls", tls.createServer], ["https", https.createServer], ["http2", http2.createSecureServer],
];
for (const [label, create] of makers) {
  let reads = 0;
  create({ get SNICallback() { reads++; return () => undefined; } });
  console.log(label, reads);
}
const once = tls.createServer({
  get SNICallback() {
    Object.defineProperty(this, "SNICallback", { value: undefined });
    return () => undefined;
  },
} as any);
console.log(once.listening);
