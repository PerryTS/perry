// checkHost() and checkEmail() check the type of their options.
import { X509Certificate, createHash, createSecretKey, generateKeyPairSync } from "node:crypto";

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

const cert: any = new X509Certificate(sanPem);
const options: any[] = [
  undefined,
  {},
  new Date(0),
  null,
  1,
  "x",
  true,
  [],
  () => 1,
  { subject: "x" },
  { subject: "" },
  { subject: null },
  { subject: 1, wildcards: 1 },
  { subject: "x", wildcards: 1 },
  { subject: undefined, wildcards: undefined },
  { subject: "default" },
  { subject: "never" },
  { wildcards: 1 },
  { wildcards: null },
  { partialWildcards: "" },
  { multiLabelWildcards: 0 },
  { singleLabelSubdomains: null },
  { singleLabelSubdomains: true },
];
for (const option of options) {
  const label = `${typeof option} ${JSON.stringify(option)}`;
  for (const [method, name] of [["checkHost", "exact.example.test"], ["checkEmail", "a@example.test"]]) {
    try {
      console.log(method, label, cert[method](name, option));
    } catch (error: any) {
      console.log(method, label, "threw", error.name, error.code, error.message);
    }
  }
}

// Any object but an array holds options, in its own enumerable properties.
class Inherited {
  get subject() {
    return "x";
  }
}
class Plain {}
class List extends Array {}
const objects: Record<string, () => any> = {
  Date: () => new Date(0),
  Map: () => new Map(),
  Set: () => new Set(),
  WeakMap: () => new WeakMap(),
  RegExp: () => /a/,
  Error: () => new Error("a"),
  Promise: () => Promise.resolve(),
  URL: () => new URL("http://a"),
  Buffer: () => Buffer.alloc(1),
  Uint8Array: () => new Uint8Array(1),
  ArrayBuffer: () => new ArrayBuffer(1),
  DataView: () => new DataView(new ArrayBuffer(1)),
  String: () => new String("a"),
  Number: () => new Number(1),
  Hash: () => createHash("sha256"),
  class: () => new Plain(),
  "no prototype": () => Object.create(null),
  Proxy: () => new Proxy({} as any, {}),
  arguments: () => (function (..._: any[]) { return arguments; })(1),
  "array of a class": () => new List(),
  "Proxy of an array": () => new Proxy([] as any, {}),
};
const attempt = (label: string, option: any) => {
  try {
    console.log(label, cert.checkHost("exact.example.test", option));
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
};
for (const [label, create] of Object.entries(objects)) {
  attempt(label, create());
  attempt(`${label}, subject`, Object.assign(create(), { subject: "x" }));
  attempt(`${label}, wildcards`, Object.assign(create(), { wildcards: 1 }));
}
attempt("private key", generateKeyPairSync("ed25519").privateKey);
attempt("secret key", createSecretKey(Buffer.alloc(8)));
attempt("private key, subject", Object.assign(generateKeyPairSync("ed25519").privateKey, { subject: "x" }));
attempt("secret key, subject", Object.assign(createSecretKey(Buffer.alloc(8)), { subject: "x" }));
attempt("certificate", cert);
attempt("inherited getter", new Inherited());
attempt("inherited", Object.create({ subject: "x" }));
attempt("not enumerable", Object.defineProperty({}, "subject", { value: "x" }));
attempt("getter", { get subject() { return "x"; } });
