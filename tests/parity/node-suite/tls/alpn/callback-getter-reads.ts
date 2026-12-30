import tls from "node:tls";

// How often a server reads the callback: a getter can throw at any read.

let reads = 0;
tls.createServer({ get ALPNCallback() { reads++; return () => undefined; } } as any);
console.log(reads);
