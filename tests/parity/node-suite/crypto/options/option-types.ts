// An option of the wrong type is refused, a boolean included. The accepted
// values beside it keep working.
import * as crypto from "node:crypto";

const sanPem = `-----BEGIN CERTIFICATE-----
MIIDQTCCAimgAwIBAgIUdM+DrVg0qioOfxnnJUQ14DHSQcAwDQYJKoZIhvcNAQEL
BQAwHjEcMBoGA1UEAwwTdW51c2VkLXN1YmplY3QudGVzdDAeFw0yNjA2MDMyMzAz
MjhaFw0yNzA2MDMyMzAzMjhaMB4xHDAaBgNVBAMME3VudXNlZC1zdWJqZWN0LnRl
c3QwggEiMA0GCSqGSIb3DQEBAQUAA4IBDwAwggEKAoIBAQCyPe7y2KXjojSt4kCi
Cw4uLwKbM4P9pfG37XfJpPkMjOloI8dTKOlw5wUokg5wDYjZg3+4etfj3RyMyweo
168rkbXZHC21v5zw34FWBthCj3bLl/B2KU76Ki0DrFSQ3XHmuMTzYieLhryewQfC
5B2u7TINIuugFWXGh/9qB3WqJn4XAJ3V4POhy9sak52Cggb8gUKVOdm1rqiXP5Xa
TioaTJqsXNrM7vJ01CioL50uBdkzrokqeZASd1/Ouo+iELPLARjmdgY1t0qsus4I
cYsHYk6SjBQspUSut6WY1bU6DjaeiD7RaIhET1RUe8OC+uagIoMimNs1xHJlJzkt
M/03AgMBAAGjdzB1MFQGA1UdEQRNMEuCDiouZXhhbXBsZS50ZXN0gg9mKi5wYXJ0
aWFsLnRlc3SCFCoubXVsdGkuZXhhbXBsZS50ZXN0ghJleGFjdC5leGFtcGxlLnRl
c3QwHQYDVR0OBBYEFMrzNiJDY7M2fpUFtLH5xvt9bHDdMA0GCSqGSIb3DQEBCwUA
A4IBAQAbV7JZllcIGWs/QZIo6f3yVyA4dzmyKEG+7PIS+SPUi5h/R9+6h5+Ess1E
7+n+IW5EP8UNq4kFJaoQRwNWRxiELUghxJKe96dsGah3NnkADTJv9hksw9x2GEtb
0r9R20cFOb6pQxL/bvNHXWUkac+OSWUeG0/7ya/lhXKwy82BP0dC7bmsPyOmc9VF
fDesTnn9TS09mCm5dIvrqx6Cv+oIyzsjm7bx4tWYGKr655r22Grmftr2hj0JQpjH
sTpZDRKnqL+RSjqPykoAaHVgEOz87TwLbtnmxbTRVjaxC2nwm+08gQnvabO4PS6z
JNYX4btmoYsWnMu+LjpBMYBf/TKz
-----END CERTIFICATE-----`;

const c: any = crypto;
(process as any).noDeprecation = true;

function show(label: string, run: () => any) {
  try {
    const r = run();
    console.log(label, Buffer.isBuffer(r) ? r.toString("hex") : r);
  } catch (err: any) {
    console.log(label, "throws", err.name, err.code, err.message);
  }
}

const key = Buffer.alloc(32, 1);
const iv = Buffer.alloc(12, 2);
const data = Buffer.from("x");
const { privateKey: rsa } = crypto.generateKeyPairSync("rsa", { modulusLength: 2048 });
const { privateKey: ec } = crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const signature = crypto.sign("sha256", data, rsa);
const cert: any = new crypto.X509Certificate(sanPem);
const byValue = { hash: c.hash, createHash: c.createHash, createCipheriv: c.createCipheriv };

for (const v of [true, false, null, undefined, "8", 7.5] as any[]) {
  show(`createHash outputLength ${v}`, () => crypto.createHash("shake128", { outputLength: v }).update("x").digest("hex"));
  show(`createHash value ${v}`, () => byValue.createHash("shake128", { outputLength: v }).update("x").digest("hex"));
  show(`hash outputLength ${v}`, () => c.hash("shake128", "x", { outputLength: v }));
  show(`hash value outputLength ${v}`, () => byValue.hash("shake128", "x", { outputLength: v }));
  show(`generateKeySync hmac ${v}`, () => crypto.generateKeySync("hmac", { length: v }).type);
  show(`generateKeySync aes ${v}`, () => crypto.generateKeySync("aes", { length: v }).type);
  show(`generateKey ${v}`, () => crypto.generateKey("hmac", { length: v }, () => {}));
  show(`getCipherInfo keyLength ${v}`, () => crypto.getCipherInfo("aes-128-cbc", { keyLength: v })?.name);
  show(`getCipherInfo ivLength ${v}`, () => crypto.getCipherInfo("aes-128-cbc", { ivLength: v })?.name);
  show(`gcm authTagLength ${v}`, () => {
    const cipher = crypto.createCipheriv("aes-256-gcm", key, iv, { authTagLength: v });
    cipher.final();
    return cipher.getAuthTag().length;
  });
  show(`createDecipheriv ${v}`, () => typeof crypto.createDecipheriv("aes-256-gcm", key, iv, { authTagLength: v }));
  show(`cbc authTagLength ${v}`, () => typeof byValue.createCipheriv("aes-256-cbc", key, Buffer.alloc(16), { authTagLength: v }));
  show(`createMac outputLength ${v}`, () => typeof c.createMac("hmac", key, { digest: "sha256", outputLength: v }));
  show(`sign padding ${v}`, () => crypto.createSign("sha256").update("x").sign({ key: rsa, padding: v }).length);
  show(`sign saltLength ${v}`, () => crypto.sign("sha256", data, { key: rsa, padding: 6, saltLength: v }).length);
  show(`verify padding ${v}`, () => crypto.createVerify("sha256").update("x").verify({ key: rsa, padding: v }, signature));
  show(`verify saltLength ${v}`, () => crypto.verify("sha256", data, { key: rsa, saltLength: v }, signature));
  if (v !== undefined) {
    for (const name of ["parallelism", "tagLength", "memory", "passes"]) {
      show(`argon2Sync ${name} ${v}`, () => c.argon2Sync("argon2id", {
        message: "x", nonce: "12345678", parallelism: 1, tagLength: 8, memory: 8, passes: 1, [name]: v,
      }));
    }
  }
}

for (const v of [true, false, null, undefined, 5] as any[]) {
  show(`hash outputEncoding ${v}`, () => c.hash("sha1", "x", { outputEncoding: v }));
  show(`hash value outputEncoding ${v}`, () => byValue.hash("sha1", "x", { outputEncoding: v }));
  show(`sign dsaEncoding ${v}`, () => typeof crypto.createSign("sha256").update("x").sign({ key: ec, dsaEncoding: v }));
  show(`verify dsaEncoding ${v}`, () => crypto.verify("sha256", data, { key: ec, dsaEncoding: v }, signature));
  show(`checkHost subject ${v}`, () => cert.checkHost("exact.example.test", { subject: v }));
  show(`checkEmail subject ${v}`, () => cert.checkEmail("x@example.test", { subject: v }));
  if (v !== undefined) show(`parsePKCS12 ${v}`, () => c.parsePKCS12(Buffer.alloc(1), { passphrase: v }));
  for (const name of ["cipher", "customization", "salt"]) {
    if (v !== undefined) show(`createMac ${name} ${v}`, () => c.createMac("hmac", key, { digest: "sha256", [name]: v }));
  }
  for (const name of ["message", "nonce"]) {
    show(`argon2Sync ${name} ${v}`, () => c.argon2Sync("argon2id", {
      message: "x", nonce: "12345678", parallelism: 1, tagLength: 8, memory: 8, passes: 1, [name]: v,
    }));
  }
}

show("dsaEncoding ieee-p1363", () => crypto.sign("sha256", data, { key: ec, dsaEncoding: "ieee-p1363" }).length);
show("dsaEncoding der", () => typeof crypto.sign("sha256", data, { key: ec, dsaEncoding: "der" }));
show("authTagLength 12", () => {
  const cipher = crypto.createCipheriv("aes-256-gcm", key, iv, { authTagLength: 12 });
  cipher.final();
  return cipher.getAuthTag().length;
});
// The option is read before the lengths of the key and the IV.
show("authTagLength before key", () => crypto.createCipheriv("aes-256-gcm", Buffer.alloc(3), iv, { authTagLength: true as any }));
show("key type before authTagLength", () => crypto.createCipheriv("aes-256-gcm", 5 as any, iv, { authTagLength: true as any }));
show("padding first", () => crypto.sign("sha256", data, { key: ec, padding: true, saltLength: true, dsaEncoding: true } as any));
