// encapsulate/decapsulate with RSA keys (RSASVE) and EC keys (DHKEM, RFC 9180).
import * as crypto from "node:crypto";

const api = crypto as any;
const base64 = (text: string) => Buffer.from(text, "base64");
function attempt(label: string, run: () => any): void {
  try {
    const value = run();
    console.log(label, "ok", value?.length ?? typeof value);
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

// What Node encapsulated: the private key, the ciphertext, the shared key.
const ecPem = `-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgUHgKWJkkTj3EjV4z
8MRBfkkSOdalws2M+YXAvURk/fmhRANCAAQnlINfX29TOaB0dQeIsHy6+/+nZ1Qs
U8Uq/e3+YklTBXDiXZCj8K7WdwRLOQg8pczD78zcN4h41z3DEP7gA6Yf
-----END PRIVATE KEY-----
`;
const rsaPem = `-----BEGIN PRIVATE KEY-----
MIICdgIBADANBgkqhkiG9w0BAQEFAASCAmAwggJcAgEAAoGBAMmPeh9UuSx9bnlf
R5svJPLIKPKuImd4UcD5ooaxX0ghKCQLMUm1Df79wR0AZyo0At8hyZBhQQGwq14E
i3MjlqSQlqD8rxG5lScJ/ZMx+0QZ6Yv2fmlL3zwdf6NpY3ERxQmnWNXbv/cd1pLg
YppId8Nrw7v+AQApgyyx0qh5goZdAgMBAAECgYAgMQUdKeflPic9xUTneREaoXNA
xyUBh4rvGi+l+YAxQfJqR0tY7UzN8/M60YyoheQLhRbvM0kxnujPvEQVYJK3btoB
xHnTadrz59sMP0iv6L4ERVLwM7Mwf4MALcgwB3KcVjZ/LxnCkvpmPjvXGhW5pwFy
WvEAKaLI7A/jtGYi1QJBAPva+wlWbfpL16MTMi/chATCiqzfsG01BWDrMOaNty0v
61HKAUbicqmSwBisFewbcK9bdc/hGJVCz/pvyw9j4zcCQQDM4J0C/BgNTEA+K4Hx
4bkszg029B2xmqEcavlzPwvPoYYc8TCmjLd6xXgGsJcMY0aQA5KNbZSBOXnTLMUY
rdULAkBFyrQALWxCjRvPe/VPYAtRiluFdmNcj/HSnropWaImKn5KZvEdpIjjxt/m
tmFI0X3TikPGfHkke6RIoQwjUqnXAkEAhDarfMKc7u/3QWeoWyU08AIlKwKMqxHD
yOgMBOB5yctOFh1cLQ8AVR1cIM0THS5v2f5ENDq0LFSgFrR8mTmNEwJAL72Az4MU
VSa5JNpVU9UaNp2DFj2AKkRjQDfji3ME0flZCENOmf5REV1FQ5BHXMF0o4wx5Mer
ZvJM5/Z/bIlVgA==
-----END PRIVATE KEY-----
`;
const sealed: [string, string, string, string][] = [
  ["P-256", ecPem,
    "BKgMiGCDFTsVPMWSXhWCY9Z3lQQyVUqfeiAQ7C/7DjKVKYfrSlMJT+m71J8fOWcYbqku6qbwl+ngQGgVrxfD49o=",
    "VKdURD0jmZNIrSpicX82018KRP5sGTy8UeAqX/9+XdU="],
  ["rsa", rsaPem,
    "PxYxw3J/Ce1Mybbk9vbsw0XpflWdeZHclf46MjzncAYtlClkRxqf8pFSGIqNtCxd1uv1KVVCP63pafRL72CI2E5YW8t1g9GXjA2du5cmY6XfC6hxykl6O8n8z+N8cBDVzRSQc6ExwISCaPnR+MRUQ/ntRgxAa/dVo8094ljsMx4=",
    "GKc6CWOBC8hxcvAwM/v8mbxes4NXe4xo+IQ9vszsg1g1Btr0t9ZvaEvERM2JJCYf5otHbT4yZi/5ziO+kCo63Z1B9IQEshacEcyBsSUa6y8+e0BMszR8qxsQTm9sRTyKZROj0cPzmMgO65Wms8oxJAdZCW1+4Dq+ypVk/Lg2KEQ="],
];
for (const [name, pem, ciphertext, shared] of sealed) {
  const opened = api.decapsulate(pem, base64(ciphertext));
  console.log(name, "opens what Node sealed:", opened.equals(base64(shared)));
}

const kinds: [string, string, any][] = [
  ["rsa 1024", "rsa", { modulusLength: 1024 }],
  ["rsa 1025", "rsa", { modulusLength: 1025 }],
  ["P-256", "ec", { namedCurve: "P-256" }],
  ["P-384", "ec", { namedCurve: "P-384" }],
  ["P-521", "ec", { namedCurve: "P-521" }],
  ["secp256k1", "ec", { namedCurve: "secp256k1" }],
  ["ed25519", "ed25519", {}],
];
for (const [name, type, options] of kinds) {
  const { publicKey, privateKey } = api.generateKeyPairSync(type, options);
  attempt(`${name} decapsulate with the public key`, () => api.decapsulate(publicKey, Buffer.alloc(3)));
  // The public half of a private key is used too.
  for (const key of [publicKey, privateKey]) {
    let sent: any;
    attempt(`${name} encapsulate ${key.type}`, () => { sent = api.encapsulate(key); });
    if (!sent) continue;
    const { ciphertext, sharedKey } = sent;
    console.log(name, ciphertext.length, sharedKey.length);
    console.log(name, "round trip", api.decapsulate(privateKey, ciphertext).equals(sharedKey));
  }
  let size = type === "rsa" ? Math.ceil(options.modulusLength / 8) : 0;
  if (!size) try { size = api.encapsulate(publicKey).ciphertext.length; } catch { size = 65; }
  const one = Buffer.alloc(size);
  one[size - 1] = 1;
  const wrong: [string, Buffer][] = [
    ["empty", Buffer.alloc(0)], ["short", Buffer.alloc(size - 1, 4)], ["long", Buffer.alloc(size + 1, 4)],
    ["zeros", Buffer.alloc(size)], ["one", one], ["ones", Buffer.alloc(size, 255)],
  ];
  for (const [label, bytes] of wrong) attempt(`${name} ${label}`, () => api.decapsulate(privateKey, bytes));
}

const rsa = crypto.createPrivateKey(rsaPem);
// An RSA ciphertext is a number: n - 2 is the largest that is taken.
const modulus = BigInt("0x" + base64(rsa.export({ format: "jwk" }).n!.replace(/-/g, "+").replace(/_/g, "/")).toString("hex"));
for (const less of [0n, 1n, 2n]) {
  const bytes = Buffer.from((modulus - less).toString(16).padStart(256, "0"), "hex");
  attempt(`modulus - ${less}`, () => api.decapsulate(rsa, bytes));
}
const ec = crypto.createPrivateKey(ecPem);
const point = base64(sealed[0][2]);
const compressed = crypto.ECDH.convertKey(point, "prime256v1", undefined, undefined, "compressed") as Buffer;
attempt("compressed point", () => api.decapsulate(ec, compressed));
const hybrid = Buffer.from(point);
hybrid[0] = 6 + (hybrid[64] & 1);
attempt("hybrid point", () => api.decapsulate(ec, hybrid));

// The ciphertext is checked before the key is parsed, and a key is no bytes.
const secret = crypto.createSecretKey(Buffer.from("secret"));
for (const value of [undefined, 1, {}, secret, rsa] as any[]) {
  attempt("ciphertext", () => api.decapsulate(rsa, value));
  attempt("bad key and ciphertext", () => api.decapsulate("no key", value));
}

const callback = (label: string) => (error: any, value: any) =>
  console.log(label, error?.code, error?.message, value?.length ?? Object.keys(value ?? {}).join());
await new Promise<void>((resolve) => {
  api.encapsulate(rsa, (error: any, value: any) => { callback("encapsulate")(error, value); resolve(); });
});
await new Promise<void>((resolve) => {
  api.decapsulate(ec, Buffer.alloc(3), (error: any, value: any) => { callback("decapsulate")(error, value); resolve(); });
});
