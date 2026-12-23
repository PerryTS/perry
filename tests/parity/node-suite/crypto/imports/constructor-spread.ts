// Every node:crypto constructor takes spread arguments in each import form:
// alone, after a plain argument, and two of them.
import crypto from "node:crypto";
import * as ns from "node:crypto";
import {
  Certificate, Cipheriv, Decipheriv, DiffieHellman, DiffieHellmanGroup, ECDH as Curve, Hash, Hmac,
  KeyObject, Sign, Verify, X509Certificate as Cert,
} from "node:crypto";
import { createRequire } from "node:module";

// Hash and Hmac warn that calling them as constructors is deprecated.
(process as any).noDeprecation = true;

const required = createRequire(import.meta.url)("node:crypto");
const pem = `-----BEGIN CERTIFICATE-----
MIIBVjCB/qADAgECAhRv5Q3t9dFyVOqtItI36jZopAv4UzAKBggqhkjOPQQDAjAR
MQ8wDQYDVQQDDAZhLnRlc3QwIBcNMjYxMjIzMDEwMzUyWhgPMjEyNjExMjkwMTAz
NTJaMBExDzANBgNVBAMMBmEudGVzdDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IA
BO8yNW/hFz2CzU5feRmAEnKVHbzzvkXH4g1edvCvh+K2ylQpA9LqfgtXRNt363PK
KAm8lkFW6WaYF/PFvijV4sKjMjAwMB0GA1UdDgQWBBQRqiQKUoSwamSsE6rgS3XU
1g7gRTAPBgNVHRMBAf8EBTADAQH/MAoGCCqGSM49BAMCA0cAMEQCH1YM7OgO3k1F
tAQpZqO4vsca55sP6UluSjgfZtznvXICIQCZ7msmaKxmOImZqSkxvTfUFlpdcmFy
QcTS+kEE52QCUw==
-----END CERTIFICATE-----`;
const key = Buffer.alloc(16, 1);
const prime = Buffer.from("ffffffffffffffc5", "hex");

const cases: Record<string, [any[], (made: any) => unknown]> = {
  Certificate: [[1], (c) => typeof c.verifySpkac],
  Cipheriv: [["aes-128-cbc", key, key], (c) => c.final("hex")],
  Decipheriv: [["aes-128-cbc", key, key], (d) => d.update("8da2c579b93265525d9ba28a17af9338", "hex", "utf8") + d.final("utf8")],
  DiffieHellman: [[prime, 2], (d) => d.getPrime("hex") + d.getGenerator("hex")],
  DiffieHellmanGroup: [["modp14"], (d) => d.getPrime("hex").length],
  ECDH: [["prime256v1"], (e) => e.generateKeys("hex").length],
  Hash: [["sha256", { outputLength: 32 }], (h) => h.update("a").digest("hex")],
  Hmac: [["sha256", "6162", { encoding: "hex" }], (h) => h.update("a").digest("hex")],
  KeyObject: [["secret", {}], (k) => typeof k],
  Sign: [["sha256"], (s) => typeof s.update("a").sign],
  Verify: [["sha256"], (v) => typeof v.update("a").verify],
  X509Certificate: [[pem], (c) => c.subject],
};

type Make = (...args: any[]) => any;
function check(form: string, name: string, alone: Make, after: Make, two: Make) {
  const [args, use] = cases[name];
  const [first, ...rest] = args;
  const show = (shape: string, run: () => unknown) => {
    try {
      console.log(form, name, shape, use(run()));
    } catch (err: any) {
      console.log(form, name, shape, "throws", err.name, err.code, err.message);
    }
  };
  show("alone", () => alone(args));
  show("after", () => after(first, rest));
  show("two", () => two([first], rest));
}

check("default", "Certificate", (a) => new (crypto as any).Certificate(...a), (f, r) => new (crypto as any).Certificate(f, ...r), (a, b) => new (crypto as any).Certificate(...a, ...b));
check("default", "Cipheriv", (a) => new (crypto as any).Cipheriv(...a), (f, r) => new (crypto as any).Cipheriv(f, ...r), (a, b) => new (crypto as any).Cipheriv(...a, ...b));
check("default", "Decipheriv", (a) => new (crypto as any).Decipheriv(...a), (f, r) => new (crypto as any).Decipheriv(f, ...r), (a, b) => new (crypto as any).Decipheriv(...a, ...b));
check("default", "DiffieHellman", (a) => new (crypto as any).DiffieHellman(...a), (f, r) => new (crypto as any).DiffieHellman(f, ...r), (a, b) => new (crypto as any).DiffieHellman(...a, ...b));
check("default", "DiffieHellmanGroup", (a) => new (crypto as any).DiffieHellmanGroup(...a), (f, r) => new (crypto as any).DiffieHellmanGroup(f, ...r), (a, b) => new (crypto as any).DiffieHellmanGroup(...a, ...b));
check("default", "ECDH", (a) => new (crypto as any).ECDH(...a), (f, r) => new (crypto as any).ECDH(f, ...r), (a, b) => new (crypto as any).ECDH(...a, ...b));
check("default", "Hash", (a) => new (crypto as any).Hash(...a), (f, r) => new (crypto as any).Hash(f, ...r), (a, b) => new (crypto as any).Hash(...a, ...b));
check("default", "Hmac", (a) => new (crypto as any).Hmac(...a), (f, r) => new (crypto as any).Hmac(f, ...r), (a, b) => new (crypto as any).Hmac(...a, ...b));
check("default", "KeyObject", (a) => new (crypto as any).KeyObject(...a), (f, r) => new (crypto as any).KeyObject(f, ...r), (a, b) => new (crypto as any).KeyObject(...a, ...b));
check("default", "Sign", (a) => new (crypto as any).Sign(...a), (f, r) => new (crypto as any).Sign(f, ...r), (a, b) => new (crypto as any).Sign(...a, ...b));
check("default", "Verify", (a) => new (crypto as any).Verify(...a), (f, r) => new (crypto as any).Verify(f, ...r), (a, b) => new (crypto as any).Verify(...a, ...b));
check("default", "X509Certificate", (a) => new (crypto as any).X509Certificate(...a), (f, r) => new (crypto as any).X509Certificate(f, ...r), (a, b) => new (crypto as any).X509Certificate(...a, ...b));

check("namespace", "Certificate", (a) => new (ns as any).Certificate(...a), (f, r) => new (ns as any).Certificate(f, ...r), (a, b) => new (ns as any).Certificate(...a, ...b));
check("namespace", "Cipheriv", (a) => new (ns as any).Cipheriv(...a), (f, r) => new (ns as any).Cipheriv(f, ...r), (a, b) => new (ns as any).Cipheriv(...a, ...b));
check("namespace", "Decipheriv", (a) => new (ns as any).Decipheriv(...a), (f, r) => new (ns as any).Decipheriv(f, ...r), (a, b) => new (ns as any).Decipheriv(...a, ...b));
check("namespace", "DiffieHellman", (a) => new (ns as any).DiffieHellman(...a), (f, r) => new (ns as any).DiffieHellman(f, ...r), (a, b) => new (ns as any).DiffieHellman(...a, ...b));
check("namespace", "DiffieHellmanGroup", (a) => new (ns as any).DiffieHellmanGroup(...a), (f, r) => new (ns as any).DiffieHellmanGroup(f, ...r), (a, b) => new (ns as any).DiffieHellmanGroup(...a, ...b));
check("namespace", "ECDH", (a) => new (ns as any).ECDH(...a), (f, r) => new (ns as any).ECDH(f, ...r), (a, b) => new (ns as any).ECDH(...a, ...b));
check("namespace", "Hash", (a) => new (ns as any).Hash(...a), (f, r) => new (ns as any).Hash(f, ...r), (a, b) => new (ns as any).Hash(...a, ...b));
check("namespace", "Hmac", (a) => new (ns as any).Hmac(...a), (f, r) => new (ns as any).Hmac(f, ...r), (a, b) => new (ns as any).Hmac(...a, ...b));
check("namespace", "KeyObject", (a) => new (ns as any).KeyObject(...a), (f, r) => new (ns as any).KeyObject(f, ...r), (a, b) => new (ns as any).KeyObject(...a, ...b));
check("namespace", "Sign", (a) => new (ns as any).Sign(...a), (f, r) => new (ns as any).Sign(f, ...r), (a, b) => new (ns as any).Sign(...a, ...b));
check("namespace", "Verify", (a) => new (ns as any).Verify(...a), (f, r) => new (ns as any).Verify(f, ...r), (a, b) => new (ns as any).Verify(...a, ...b));
check("namespace", "X509Certificate", (a) => new (ns as any).X509Certificate(...a), (f, r) => new (ns as any).X509Certificate(f, ...r), (a, b) => new (ns as any).X509Certificate(...a, ...b));

// @ts-ignore
check("named", "Certificate", (a) => new Certificate(...a), (f, r) => new Certificate(f, ...r), (a, b) => new Certificate(...a, ...b));
// @ts-ignore
check("named", "Cipheriv", (a) => new Cipheriv(...a), (f, r) => new Cipheriv(f, ...r), (a, b) => new Cipheriv(...a, ...b));
// @ts-ignore
check("named", "Decipheriv", (a) => new Decipheriv(...a), (f, r) => new Decipheriv(f, ...r), (a, b) => new Decipheriv(...a, ...b));
// @ts-ignore
check("named", "DiffieHellman", (a) => new DiffieHellman(...a), (f, r) => new DiffieHellman(f, ...r), (a, b) => new DiffieHellman(...a, ...b));
// @ts-ignore
check("named", "DiffieHellmanGroup", (a) => new DiffieHellmanGroup(...a), (f, r) => new DiffieHellmanGroup(f, ...r), (a, b) => new DiffieHellmanGroup(...a, ...b));
// @ts-ignore
check("named", "ECDH", (a) => new Curve(...a), (f, r) => new Curve(f, ...r), (a, b) => new Curve(...a, ...b));
// @ts-ignore
check("named", "Hash", (a) => new Hash(...a), (f, r) => new Hash(f, ...r), (a, b) => new Hash(...a, ...b));
// @ts-ignore
check("named", "Hmac", (a) => new Hmac(...a), (f, r) => new Hmac(f, ...r), (a, b) => new Hmac(...a, ...b));
// @ts-ignore
check("named", "KeyObject", (a) => new KeyObject(...a), (f, r) => new KeyObject(f, ...r), (a, b) => new KeyObject(...a, ...b));
// @ts-ignore
check("named", "Sign", (a) => new Sign(...a), (f, r) => new Sign(f, ...r), (a, b) => new Sign(...a, ...b));
// @ts-ignore
check("named", "Verify", (a) => new Verify(...a), (f, r) => new Verify(f, ...r), (a, b) => new Verify(...a, ...b));
// @ts-ignore
check("named", "X509Certificate", (a) => new Cert(...a), (f, r) => new Cert(f, ...r), (a, b) => new Cert(...a, ...b));

check("require", "Certificate", (a) => new required.Certificate(...a), (f, r) => new required.Certificate(f, ...r), (a, b) => new required.Certificate(...a, ...b));
check("require", "Cipheriv", (a) => new required.Cipheriv(...a), (f, r) => new required.Cipheriv(f, ...r), (a, b) => new required.Cipheriv(...a, ...b));
check("require", "Decipheriv", (a) => new required.Decipheriv(...a), (f, r) => new required.Decipheriv(f, ...r), (a, b) => new required.Decipheriv(...a, ...b));
check("require", "DiffieHellman", (a) => new required.DiffieHellman(...a), (f, r) => new required.DiffieHellman(f, ...r), (a, b) => new required.DiffieHellman(...a, ...b));
check("require", "DiffieHellmanGroup", (a) => new required.DiffieHellmanGroup(...a), (f, r) => new required.DiffieHellmanGroup(f, ...r), (a, b) => new required.DiffieHellmanGroup(...a, ...b));
check("require", "ECDH", (a) => new required.ECDH(...a), (f, r) => new required.ECDH(f, ...r), (a, b) => new required.ECDH(...a, ...b));
check("require", "Hash", (a) => new required.Hash(...a), (f, r) => new required.Hash(f, ...r), (a, b) => new required.Hash(...a, ...b));
check("require", "Hmac", (a) => new required.Hmac(...a), (f, r) => new required.Hmac(f, ...r), (a, b) => new required.Hmac(...a, ...b));
check("require", "KeyObject", (a) => new required.KeyObject(...a), (f, r) => new required.KeyObject(f, ...r), (a, b) => new required.KeyObject(...a, ...b));
check("require", "Sign", (a) => new required.Sign(...a), (f, r) => new required.Sign(f, ...r), (a, b) => new required.Sign(...a, ...b));
check("require", "Verify", (a) => new required.Verify(...a), (f, r) => new required.Verify(f, ...r), (a, b) => new required.Verify(...a, ...b));
check("require", "X509Certificate", (a) => new required.X509Certificate(...a), (f, r) => new required.X509Certificate(f, ...r), (a, b) => new required.X509Certificate(...a, ...b));

// Spread values are read once, from left to right.
function* pieces(...values: any[]) {
  for (const value of values) {
    console.log("piece", typeof value);
    yield value;
  }
}
// @ts-ignore
console.log(new Hmac(...pieces("sha256"), ...pieces("key")).update("a").digest("hex"));
