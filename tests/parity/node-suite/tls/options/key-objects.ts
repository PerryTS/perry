// key, cert, ca, crl, pfx and passphrase take texts and bytes, not the key objects of node:crypto.
import * as crypto from "node:crypto"; import * as tls from "node:tls"; import * as https from "node:https"; import * as http2 from "node:http2";
const { privateKey, publicKey } = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" }), secret = crypto.createSecretKey(crypto.randomBytes(16));
const webKey = await crypto.subtle.generateKey({ name: "HMAC", hash: "SHA-256" }, true, ["sign"]), pem = privateKey.export({ type: "pkcs8", format: "pem" });
const show = (label: string, f: () => any) => { let r; try { f()?.close?.(); r = "accepted"; } catch (e: any) { r = e.name + " " + e.code + " " + e.message; } console.log(label, r); };
const makes: Record<string, (options: any) => any> = { createSecureContext: (o) => { tls.createSecureContext(o); }, "tls.createServer": (o) => tls.createServer(o), "https.createServer": (o) => https.createServer(o), "http2.createSecureServer": (o) => http2.createSecureServer(o), setSecureContext: (o) => { tls.createServer().setSecureContext(o); }, addContext: (o) => { tls.createServer().addContext("a.test", o); } };
for (const [make, f] of Object.entries(makes)) for (const [name, key] of Object.entries({ private: privateKey, public: publicKey, secret, webKey })) for (const option of ["key", "cert", "ca", "crl", "pfx"]) {
  show(`${make} ${option}: ${name}`, () => f({ [option]: key })); show(`${make} ${option}: [${name}]`, () => f({ [option]: [key] }));
}
for (const [name, key] of Object.entries({ private: privateKey, public: publicKey, secret, webKey })) {
  show(`{ pem: ${name} }`, () => { tls.createSecureContext({ key: [{ pem: key }] } as any); });
  show(`{ pem, passphrase: ${name} }`, () => { tls.createSecureContext({ key: [{ pem, passphrase: key }] } as any); });
  show(`{ buf: ${name} }`, () => { tls.createSecureContext({ pfx: [{ buf: key }] } as any); });
  show(`passphrase: ${name}`, () => { tls.createSecureContext({ key: pem, passphrase: key } as any); });
}
show("text", () => { tls.createSecureContext({ key: pem }); });
show("bytes", () => { tls.createSecureContext({ key: Buffer.from(pem) }); });
