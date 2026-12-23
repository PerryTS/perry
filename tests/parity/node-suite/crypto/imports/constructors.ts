// Every constructor node:crypto exports, through each import form.
import crypto from "node:crypto";
import * as ns from "node:crypto";
import {
  Certificate, Cipheriv, Decipheriv, DiffieHellman, DiffieHellmanGroup, ECDH as Curve, Hash, Hmac,
  KeyObject, Sign, Verify, X509Certificate,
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
const secretKey = crypto.createSecretKey(key);
const { publicKey, privateKey } = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" });

function show(label: string, run: () => unknown) {
  try {
    console.log(label, run());
  } catch (err: any) {
    console.log(label, "throws", err.name, err.code, err.message);
  }
}

function useAll(form: string, make: Record<string, (...args: any[]) => any>) {
  show(`${form} Certificate`, () => typeof make.Certificate().verifySpkac);
  show(`${form} Cipheriv`, () => {
    const c = make.Cipheriv("aes-128-cbc", key, key);
    return c.update("abc", "utf8", "hex") + c.final("hex");
  });
  show(`${form} Decipheriv`, () => {
    const d = make.Decipheriv("aes-128-cbc", key, key);
    return d.update("8da2c579b93265525d9ba28a17af9338", "hex", "utf8") + d.final("utf8");
  });
  show(`${form} DiffieHellman`, () => make.DiffieHellman(prime, 2).getPrime("hex"));
  show(`${form} DiffieHellmanGroup`, () => make.DiffieHellmanGroup("modp14").getPrime("hex").length);
  show(`${form} ECDH`, () => make.ECDH("prime256v1").generateKeys("hex").length);
  show(`${form} Hash`, () => make.Hash("sha256").update("a").digest("hex"));
  show(`${form} Hmac`, () => make.Hmac("sha256", key).update("a").digest("hex"));
  show(`${form} Sign`, () => typeof make.Sign("sha256").update("a").sign);
  show(`${form} Verify`, () => typeof make.Verify("sha256").update("a").verify);
  show(`${form} X509Certificate`, () => {
    const cert = make.X509Certificate(pem);
    return [cert.subject, cert.checkHost("a.test"), cert.toLegacyObject().subject.CN].join(" ");
  });
  show(`${form} KeyObject kind`, () => make.KeyObject("other", {}));
  show(`${form} KeyObject handle`, () => make.KeyObject("secret", {}));
  for (const bad of [undefined, 1, {}]) {
    show(`${form} Hash bad`, () => make.Hash(bad));
    show(`${form} Hmac bad`, () => make.Hmac(bad, key));
    show(`${form} Hmac bad key`, () => make.Hmac("sha256", bad));
    show(`${form} Cipheriv bad`, () => make.Cipheriv(bad, key, key));
    show(`${form} X509Certificate bad`, () => make.X509Certificate(bad));
  }
  show(`${form} X509Certificate ArrayBuffer`, () => make.X509Certificate(new ArrayBuffer(4)));
  for (const k of [secretKey, publicKey, privateKey]) {
    show(`${form} X509Certificate ${k.type} key`, () => make.X509Certificate(k));
  }
}

useAll("default", {
  Certificate: () => new crypto.Certificate(),
  Cipheriv: (a: any, b: any, c: any) => new crypto.Cipheriv(a, b, c),
  Decipheriv: (a: any, b: any, c: any) => new crypto.Decipheriv(a, b, c),
  DiffieHellman: (a: any, b: any) => new crypto.DiffieHellman(a, b),
  DiffieHellmanGroup: (a: any) => new crypto.DiffieHellmanGroup(a),
  ECDH: (a: any) => new crypto.ECDH(a),
  Hash: (a: any) => new crypto.Hash(a),
  Hmac: (a: any, b: any) => new crypto.Hmac(a, b),
  KeyObject: (a: any, b: any) => new crypto.KeyObject(a, b),
  Sign: (a: any) => new crypto.Sign(a),
  Verify: (a: any) => new crypto.Verify(a),
  X509Certificate: (a: any) => new crypto.X509Certificate(a),
});
useAll("namespace", {
  Certificate: () => new ns.Certificate(),
  Cipheriv: (a: any, b: any, c: any) => new ns.Cipheriv(a, b, c),
  Decipheriv: (a: any, b: any, c: any) => new ns.Decipheriv(a, b, c),
  DiffieHellman: (a: any, b: any) => new ns.DiffieHellman(a, b),
  DiffieHellmanGroup: (a: any) => new ns.DiffieHellmanGroup(a),
  ECDH: (a: any) => new ns.ECDH(a),
  Hash: (a: any) => new ns.Hash(a),
  Hmac: (a: any, b: any) => new ns.Hmac(a, b),
  KeyObject: (a: any, b: any) => new ns.KeyObject(a, b),
  Sign: (a: any) => new ns.Sign(a),
  Verify: (a: any) => new ns.Verify(a),
  X509Certificate: (a: any) => new ns.X509Certificate(a),
});
useAll("named", {
  Certificate: () => new Certificate(),
  Cipheriv: (a: any, b: any, c: any) => new Cipheriv(a, b, c),
  Decipheriv: (a: any, b: any, c: any) => new Decipheriv(a, b, c),
  DiffieHellman: (a: any, b: any) => new DiffieHellman(a, b),
  DiffieHellmanGroup: (a: any) => new DiffieHellmanGroup(a),
  ECDH: (a: any) => new Curve(a),
  Hash: (a: any) => new Hash(a),
  Hmac: (a: any, b: any) => new Hmac(a, b),
  KeyObject: (a: any, b: any) => new KeyObject(a, b),
  Sign: (a: any) => new Sign(a),
  Verify: (a: any) => new Verify(a),
  X509Certificate: (a: any) => new X509Certificate(a),
});
useAll("require", {
  Certificate: () => new required.Certificate(),
  Cipheriv: (a: any, b: any, c: any) => new required.Cipheriv(a, b, c),
  Decipheriv: (a: any, b: any, c: any) => new required.Decipheriv(a, b, c),
  DiffieHellman: (a: any, b: any) => new required.DiffieHellman(a, b),
  DiffieHellmanGroup: (a: any) => new required.DiffieHellmanGroup(a),
  ECDH: (a: any) => new required.ECDH(a),
  Hash: (a: any) => new required.Hash(a),
  Hmac: (a: any, b: any) => new required.Hmac(a, b),
  KeyObject: (a: any, b: any) => new required.KeyObject(a, b),
  Sign: (a: any) => new required.Sign(a),
  Verify: (a: any) => new required.Verify(a),
  X509Certificate: (a: any) => new required.X509Certificate(a),
});

// A binding that shadows the import wins.
{
  class Hmac {
    own = true;
  }
  console.log("shadowed", new Hmac().own);
}

// Hash, Hmac and the ciphers also construct when called.
show("called Hash", () => (ns as any).Hash("md5").update("a").digest("hex"));
show("called Hmac", () => (ns as any).Hmac("md5", "k").update("a").digest("hex"));
show("called Cipheriv", () => (ns as any).Cipheriv("aes-128-cbc", key, key).final("hex"));

// Every argument is evaluated, the ignored ones too.
let calls = 0;
const more = (value?: unknown) => (calls++, value as any);
// @ts-ignore
new DiffieHellmanGroup("modp14", more(), more(), more(), more(), more());
// @ts-ignore
new crypto.DiffieHellmanGroup("modp14", more());
// @ts-ignore
new crypto.DiffieHellman(prime, 2, undefined, undefined, more());
// @ts-ignore
new X509Certificate(pem, more(), more());
console.log("evaluated", calls);
