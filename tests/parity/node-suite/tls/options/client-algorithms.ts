import tls from "node:tls";
import * as https from "node:https";
import { readFileSync } from "node:fs";
import { ecdsa } from "../fixtures/ecdsa-pair.js";

// `ciphers`, `sigalgs`, `ecdhCurve` and `secureOptions` of a client.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}`, import.meta.url));
const key = [read("localhost-key.pem"), ecdsa];
const cert = [read("localhost-cert.pem"), ecdsa];
const SSL_OP_NO_TLSv1_2 = 0x08000000;
const SSL_OP_NO_TLSv1_3 = 0x20000000;

const offers: Record<string, any> = {
  "one cipher": { maxVersion: "TLSv1.2", ciphers: "ECDHE-RSA-AES256-GCM-SHA384" },
  "a cipher of TLS 1.2 keeps TLS 1.3": { ciphers: "ECDHE-RSA-AES256-GCM-SHA384" },
  "a cipher of TLS 1.3": { ciphers: "TLS_CHACHA20_POLY1305_SHA256" },
  "a cipher of TLS 1.3 and one that not every build has": { ciphers: "TLS_AES_128_GCM_SHA256:DHE-RSA-AES128-GCM-SHA256" },
  "FIPS": { maxVersion: "TLSv1.2", ciphers: "FIPS:!aECDSA:!AES128" },
  "an alias": { maxVersion: "TLSv1.2", ciphers: "ECDHE+CHACHA20:!aECDSA" },
  "an unknown name between": { maxVersion: "TLSv1.2", ciphers: "FOO:ECDHE-ECDSA-AES128-GCM-SHA256:BAR" },
  "sigalgs of ECDSA": { sigalgs: "ecdsa_secp256r1_sha256" },
  "sigalgs of RSA": { sigalgs: "rsa_pss_rsae_sha256:RSA+SHA1" },
  "a curve": { ecdhCurve: "P-384" },
  "curves": { ecdhCurve: "prime256v1:X25519" },
  "no TLS 1.3": { secureOptions: SSL_OP_NO_TLSv1_3, ciphers: "ECDHE-RSA-AES128-GCM-SHA256" },
  "no TLS 1.2": { secureOptions: SSL_OP_NO_TLSv1_2 },
};

const attempt = (options: any) => {
  try {
    tls.createSecureContext(options);
    console.log(options, "ok");
  } catch (error: any) {
    console.log(options, error.name, error.code, error.message);
  }
};

const server = https.createServer({ key, cert }, (request, response) => {
  const socket = request.socket as tls.TLSSocket;
  response.end(`${socket.getProtocol()} ${socket.getCipher().name}`);
});
server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as { port: number };
  const target = { host: "127.0.0.1", port, rejectUnauthorized: false };
  for (const [name, options] of Object.entries(offers)) {
    const own = await new Promise((done) => {
      const socket = tls.connect({ ...target, ...options }, () => {
        done(`${socket.getProtocol()} ${socket.getCipher().name} ${socket.getPeerCertificate().subject.CN}`);
        socket.destroy();
      });
      socket.on("error", (error: any) => done(error.code));
    });
    const request = await new Promise((done) => {
      https.get({ ...target, ...options, agent: false }, (response) => {
        response.on("data", (chunk) => done(String(chunk)));
      }).on("error", (error: any) => done(error.code));
    });
    // Without preference of the client the default cipher is the server's to choose.
    const chooses = "ciphers" in options;
    const shown = (text: any) => (chooses ? text : text.replace(/ TLS_\S+| ECDHE-\S+/, ""));
    console.log(`${name}:`, shown(own), "|", shown(request));
  }
  const agent = new https.Agent({ ca: cert });
  const ca: any = 123;
  const status = await new Promise((done) => {
    https.get({ host: "127.0.0.1", port, agent, ca, checkServerIdentity: () => undefined }, (response) => {
      response.resume();
      done(response.statusCode);
    }).on("error", (error: any) => done(error.code));
  });
  console.log("the ca of the agent wins:", status);
  agent.destroy();
  server.close();
  tls.DEFAULT_CIPHERS = "NOT_A_CIPHER";
  attempt({});
  attempt(undefined);
  attempt(null);
  attempt({ ciphers: "DEFAULT" });
  try {
    https.get(`https://127.0.0.1:${port}/`).on("error", (error: any) => console.log("url", error.code));
  } catch (error: any) {
    console.log("url throws", error.code);
  }
});

for (const ciphers of ["", null, "NOT_A_CIPHER", "!ALL", "TLS_FOO", "ALL@SECLEVEL=9", "DEFAULT@SECLEVEL=1", ":", 1]) {
  attempt({ ciphers });
}
for (const sigalgs of ["", null, "foo", "RSA+MD5", "?foo:ed25519", "RSA+SHA256:foo", 1]) attempt({ sigalgs });
for (const ecdhCurve of ["", "auto", "DEFAULT", "not-a-curve", "P-256:nope", "secp384r1/X25519", null]) attempt({ ecdhCurve });
for (const secureOptions of [0, "1", 1.5]) attempt({ secureOptions });
attempt({ clientCertEngine: 1 });
