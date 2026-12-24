import * as tls from "node:tls";
import * as https from "node:https";
import * as http2 from "node:http2";
import { readFileSync } from "node:fs";

// The ciphers, signatures and groups of a server decide which clients get in.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url), "utf8");
const pair = { key: read("localhost-key"), cert: read("localhost-cert") };

const kinds: Record<string, (options: any) => any> = {
  tls: (options) => tls.createServer(options, (socket) => socket.on("error", () => {})),
  https: (options) => https.createServer(options),
  http2: (options) => http2.createSecureServer({ ...options, allowHTTP1: true }),
};

const connect = (kind: string, options: any, client: any, prepare?: (server: any) => void) =>
  new Promise<string>((done) => {
    const server = kinds[kind]({ ...pair, ...options });
    prepare?.(server);
    server.on("tlsClientError", () => {});
    server.on("sessionError", () => {});
    server.listen(0, "127.0.0.1", () => {
      const socket = tls.connect({ host: "127.0.0.1", port: server.address().port, rejectUnauthorized: false, ...client });
      const end = (text: string) => {
        socket.destroy();
        server.close(() => done(text));
      };
      socket.once("secureConnect", () => end(socket.getCipher().name));
      socket.once("error", () => end("refused"));
    });
  });

const aes128 = "ECDHE-RSA-AES128-GCM-SHA256";
const aes256 = "ECDHE-RSA-AES256-GCM-SHA384";
const old = { maxVersion: "TLSv1.2" };
const clientFirst = { ciphers: `${aes256}:${aes128}` };
const cases: [string, any, any][] = [
  ["ciphers refused", { ...old, ciphers: aes256 }, { ciphers: aes128 }],
  ["ciphers shared", { ...old, ciphers: aes256 }, { ciphers: `${aes128}:${aes256}` }],
  ["sigalgs refused", { sigalgs: "rsa_pss_rsae_sha512" }, { sigalgs: "rsa_pss_rsae_sha256" }],
  ["sigalgs shared", { sigalgs: "rsa_pss_rsae_sha512" }, { sigalgs: "rsa_pss_rsae_sha256:rsa_pss_rsae_sha512" }],
  ["ecdhCurve refused", { ecdhCurve: "P-384" }, { ecdhCurve: "X25519" }],
  ["ecdhCurve shared", { ecdhCurve: "P-384" }, { ecdhCurve: "X25519:P-384" }],
  ["no TLS 1.3", { secureOptions: 536870912 }, { minVersion: "TLSv1.3" }],
  ["default order", {}, {}],
  ["default order 1.2", old, clientFirst],
  ["client order", { ...old, honorCipherOrder: false }, clientFirst],
  ["client order null", { ...old, honorCipherOrder: null }, clientFirst],
  ["server order by option", { ...old, honorCipherOrder: false, secureOptions: 4194304 }, clientFirst],
];
for (const [name, options, client] of cases) {
  for (const kind in kinds) console.log(name, kind, await connect(kind, options, client));
}

// The algorithms of an added context do not count, and those of setSecureContext do.
const named = { ...pair, ciphers: aes256, sigalgs: "rsa_pss_rsae_sha512", ecdhCurve: "P-384" };
for (const kind in kinds) {
  const client = { servername: "a.test", ciphers: aes128, sigalgs: "rsa_pss_rsae_sha256", ecdhCurve: "X25519" };
  console.log("addContext", kind, await connect(kind, old, client, (server) => server.addContext("a.test", named)));
  console.log("setSecureContext", kind, await connect(kind, old, client, (server) => server.setSecureContext(named)));
}

for (const options of [{ ciphers: "NOPE" }, { ciphers: 1 }, { sigalgs: "" }, { ecdhCurve: "nope" }] as any[]) {
  for (const kind in kinds) {
    try {
      kinds[kind]({ ...pair, ...options });
      console.log(kind, "ok");
    } catch (error: any) {
      console.log(kind, error.name, error.code, error.message);
    }
  }
}
