// A private key of a type that Perry cannot use is still a private key:
// createPrivateKey() returns a KeyObject for it, and only a use of it can throw.
import * as crypto from "node:crypto";

const pem = (label: string, body: string) =>
  `-----BEGIN ${label}-----\n${body.match(/.{1,64}/g)!.join("\n")}\n-----END ${label}-----\n`;
// Throwaway keys: the label and the DER in base64.
const keys: Record<string, [string, string]> = {
  "Ed448": [
    "PRIVATE KEY",
    "MEcCAQAwBQYDK2VxBDsEOU+pe3fYypURk4sJnyuUR/isSLPNV1c5H10TUjKp7WBPD3rK9Xy0+LENa+iyCSi4" +
      "Zirl7B+GdSfuKg==",
  ],
  "X448": [
    "PRIVATE KEY",
    "MEYCAQAwBQYDK2VvBDoEOIzD7KnMZZnCfxp9v2q57ME0nINmv0fG5dw73yyiP2XXwakliOpYbqYG2K8hEmoA" +
      "ees6dPMJnwjL",
  ],
  "DSA": [
    "PRIVATE KEY",
    "MIIBSwIBADCCASsGByqGSM44BAEwggEeAoGBAIEdISWc/sHzOTgsBNh2BlRggt1Qc6c5pzdp83tzqA0SjfCI" +
      "d8s0jWjZLO+cr1vHiRczEAQJckEeTS0cTKcuvyeiRfqw8tHv7Ik4XdMRqP7GPkALWQR56qhLDFZRvHh/nl0q" +
      "mWfqklvfGbnrAKbFZwNst3wwlLFWF/BEnN6DjXIdAhUAzCwNnnqgA3bzbdpfvEb6yQAQ5HkCgYAySo6R/70X" +
      "dgXyw69jmzn4otIN5/CpkjzUhY/7Mkyi4GVeElYYhRWLDDTOZJKbWX9o4/fHMXGe5fSWOuqKXLEYHp75CkWt" +
      "BwcqSDrgZ0EUtWP3H6GZR8xElcFUgza8iN1/+R0fKG00tfMw7llkUGBfxho2Vd1hKplJpA0zRxL2aQQXAhUA" +
      "uT9bpHb2Jz6wIPcfHVn/y7sCY0A=",
  ],
  "DSA, traditional": [
    "DSA PRIVATE KEY",
    "MIIBuwIBAAKBgQCBHSElnP7B8zk4LATYdgZUYILdUHOnOac3afN7c6gNEo3wiHfLNI1o2SzvnK9bx4kXMxAE" +
      "CXJBHk0tHEynLr8nokX6sPLR7+yJOF3TEaj+xj5AC1kEeeqoSwxWUbx4f55dKpln6pJb3xm56wCmxWcDbLd8" +
      "MJSxVhfwRJzeg41yHQIVAMwsDZ56oAN2823aX7xG+skAEOR5AoGAMkqOkf+9F3YF8sOvY5s5+KLSDefwqZI8" +
      "1IWP+zJMouBlXhJWGIUViww0zmSSm1l/aOP3xzFxnuX0ljrqilyxGB6e+QpFrQcHKkg64GdBFLVj9x+hmUfM" +
      "RJXBVIM2vIjdf/kdHyhtNLXzMO5ZZFBgX8YaNlXdYSqZSaQNM0cS9mkCgYBphqpzn45xVTgkTgf6aFPoNfRP" +
      "52YiQvCCybMP4Pu7xc45DoHSfHkDeF/ZPr+yeG8Gp50O4ouCtk06kUDOa5DLFuwdmV8pW7uFDPTH57nHFaTR" +
      "7GKaWQo0Pgy5tt9x8/xzPP9NKAAx28u40FCAV5G0MEJKqFvhM3jZLMui1CrnawIVALk/W6R29ic+sCD3Hx1Z" +
      "/8u7AmNA",
  ],
  "DH": [
    "PRIVATE KEY",
    "MIH4AgEAMIHVBgkqhkiG9w0BAwEwgccCgcEA///////////JD9qiIWjCNMTGYouA3BzRKQJOCIpnzHQCC76m" +
      "OxObIlFKCHmONATd75UZs806QxswKwpt8l8UN0/hNW1tUcJF5IW1dmJefsb0TELppjftawv/XLb0Brft7jhr" +
      "+1qJn6WunyQRfEsf5kkoZlHs5Fs9wgB8uKFjvwWY2kg2HFXTmmkWP6j9JM9fg2VdI9yjrZYcYvNWIIVSu57V" +
      "KQdwlpZtZww1Tkq8mATxdGwIyiNzJ///////////AgECBBsCGSMLEpXx2ISsGcXMFXYj1Vvcdeom84sfJKw=",
  ],
  "P-224": [
    "PRIVATE KEY",
    "MHgCAQAwEAYHKoZIzj0CAQYFK4EEACEEYTBfAgEBBBxKTp3RG49ByfU4EykJAXKngij3kXbMh7blukoJoTwD" +
      "OgAE720xyipCcO/FTNi6KYYVcRzSJuCu+04qRFjKXD7HqFWWLi4vvCokjgXvwxmD9pVgvoZTBQuL+ss=",
  ],
  "P-224, SEC1": [
    "EC PRIVATE KEY",
    "MGgCAQEEHEpOndEbj0HJ9TgTKQkBcqeCKPeRdsyHtuW6SgmgBwYFK4EEACGhPAM6AATvbTHKKkJw78VM2Lop" +
      "hhVxHNIm4K77TipEWMpcPseoVZYuLi+8KiSOBe/DGYP2lWC+hlMFC4v6yw==",
  ],
  "Brainpool": [
    "PRIVATE KEY",
    "MIGIAgEAMBQGByqGSM49AgEGCSskAwMCCAEBBwRtMGsCAQEEIDMIcad8E3cJOS/9hnKixdmg4qf3cZ5ekeNZ" +
      "hbLOc9UQoUQDQgAEbw4u22PKRSEEPVDISpM+MPZzLXZJTf0irgSGr44X+DQD9Koe2zRUamg0nYRn1CwNHkEl" +
      "3C3MleE99eSQ6Tpi6A==",
  ],
  "explicit P-256": [
    "PRIVATE KEY",
    "MIIBeQIBADCCAQMGByqGSM49AgEwgfcCAQEwLAYHKoZIzj0BAQIhAP////8AAAABAAAAAAAAAAAAAAAA////" +
      "////////////MFsEIP////8AAAABAAAAAAAAAAAAAAAA///////////////8BCBaxjXYqjqT57PrvVV2mIa8" +
      "ZR0GsMxTsPY7zjw+J9JgSwMVAMSdNgiG5wSTamZ44ROdJreBn36QBEEEaxfR8uEsQkf4vOblY6RA8ncDfYEt" +
      "6zOg9KE5RdiYwpZP40Li/hp/m47n60p8D54WK84zV2sxXs7LtkBoN79R9QIhAP////8AAAAA//////////+8" +
      "5vqtpxeehPO5ysL8YyVRAgEBBG0wawIBAQQgyMKvaemGUq9p1kyp/QM+kBoqEwpt7oF+7OHNgrq/Y9mhRANC" +
      "AARC+s4volapnv4iEcE/uY9q8FLa9LPRIav3poGEkcTbEcaUrWvIL96T5UProoRq8XgvaMnVA80U5dNaB4Xm" +
      "uteK",
  ],
  "explicit P-256, SEC1": [
    "EC PRIVATE KEY",
    "MIIBaAIBAQQgyMKvaemGUq9p1kyp/QM+kBoqEwpt7oF+7OHNgrq/Y9mggfowgfcCAQEwLAYHKoZIzj0BAQIh" +
      "AP////8AAAABAAAAAAAAAAAAAAAA////////////////MFsEIP////8AAAABAAAAAAAAAAAAAAAA////////" +
      "///////8BCBaxjXYqjqT57PrvVV2mIa8ZR0GsMxTsPY7zjw+J9JgSwMVAMSdNgiG5wSTamZ44ROdJreBn36Q" +
      "BEEEaxfR8uEsQkf4vOblY6RA8ncDfYEt6zOg9KE5RdiYwpZP40Li/hp/m47n60p8D54WK84zV2sxXs7LtkBo" +
      "N79R9QIhAP////8AAAAA//////////+85vqtpxeehPO5ysL8YyVRAgEBoUQDQgAEQvrOL6JWqZ7+IhHBP7mP" +
      "avBS2vSz0SGr96aBhJHE2xHGlK1ryC/ek+VD66KEavF4L2jJ1QPNFOXTWgeF5rrXig==",
  ],
  "SM2 curve": [
    "PRIVATE KEY",
    "MIGHAgEAMBMGByqGSM49AgEGCCqBHM9VAYItBG0wawIBAQQg6731ldlo8enhvyf6jC24eySxJ4NbsWCAUVG/" +
      "1xxW4S2hRANCAATxzZ+W7wxf4+PDmJc4beEDixmplMxOF07OqtGZ3ZXvhiNND0byZ7gil/QTgs9cI6YZ3qQf" +
      "5Ha9bB2HUF3INpJr",
  ],
  "SM2 curve, explicit": [
    "PRIVATE KEY",
    "MIIBYQIBADCB7AYHKoZIzj0CATCB4AIBATAsBgcqhkjOPQEBAiEA/////v////////////////////8AAAAA" +
      "//////////8wRAQg/////v////////////////////8AAAAA//////////wEICjp+p6dn140TVqeS89lCafz" +
      "l4n1FauPkt28vUFNlA6TBEEEMsSuLB8ZgRlfmQRGajnJlI/jC7/yZgvhcVpFiTNMdMe8Nzai9PZ3nFm9zuNr" +
      "aSFT0KmHfMYqR0AC3zLlITnwoAIhAP////7///////////////9yA99rIcYFK1O79Ak51UEjAgEBBG0wawIB" +
      "AQQg3423JYhw+5HVB6IOl6puQRJf7aWinvk58c+f8aQmc0WhRANCAASLWPcMJx+21S/3V1E4tmWb1XAFvvSP" +
      "xMaP8gCwdryfsNB2mt4V6XLM+jLhxSzo9T2BPx0giv67waFgPFKfEGBd",
  ],
  "three primes": [
    "RSA PRIVATE KEY",
    "MCgCAQECAWkCAQUCAQUCAQMCAQUCAQECAQECAQIwCzAJAgEHAgEFAgEB",
  ],
  "SLH-DSA": [
    "PRIVATE KEY",
    "MFICAQAwCwYJYIZIAWUDBAMVBEDhWf5pzp/N0nqa5XfjhAAYnC5X7IVs7Qwuhdr63+r7uYkWc8b+OlyGYfS7" +
      "pPTTTJIF1SgtqQVOCm4Bgc1F8HAD",
  ],
};
const encrypted: Record<string, string> = {
  Ed448: 
      "MIGzMF8GCSqGSIb3DQEFDTBSMDEGCSqGSIb3DQEFDDAkBBDH+rlDU9h9fEKhKX1OIhwjAgIIADAMBggqhkiG" +
      "9w0CCQUAMB0GCWCGSAFlAwQBKgQQevP5YpYN93R3AzwiQ9hdZgRQNBsszArVGjgjXIgKRfOQeXvq6QFW3La7" +
      "HhmmQ82O0ADNyQKlQZwjOq1MkBewRR/GIAsLBk/pDznBd7cLRMyQDvykaxSDBrbzabpgDHak7zw=",
  "P-224": 
      "MIHkMF8GCSqGSIb3DQEFDTBSMDEGCSqGSIb3DQEFDDAkBBDDSL4HI+vPsA6XPM+vXHEYAgIIADAMBggqhkiG" +
      "9w0CCQUAMB0GCWCGSAFlAwQBKgQQljgWZG4bR9hYLCtuHDQ5uQSBgK7riQZtJTOtRNjvmYffuuwtphHbZSQs" +
      "fUjiHiclu91XBNljEauODIp6bxO01ApnnGBBA0Bj1c3HJa495U7yJgZzVOQsA65KvJdvMX1vQnpqeDuzp5aW" +
      "EuRtkHkIDLyuZn5DsnXClvvgW7tNBGVS4B9Z2nfl79llwm+Ei564LtS2",
};

const attempt = (label: string, run: () => any) => {
  try {
    const key = run();
    console.log(label, key.type, key.asymmetricKeyType, key instanceof crypto.KeyObject);
    return key;
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
};
// Node can use most of these keys; Perry says why it cannot.
const worksOrNamesTheType = (label: string, run: () => unknown) => {
  try {
    run();
    console.log(label, "ok");
  } catch (error: any) {
    console.log(label, error.message === "The key type is not supported" ? "ok" : error.message);
  }
};
const data = Buffer.from("data");

for (const [name, [label, body]] of Object.entries(keys)) {
  const text = pem(label, body);
  const key = attempt(name, () => crypto.createPrivateKey(text));
  attempt(`${name} after other text`, () => crypto.createPrivateKey(`words\n${text}`));
  attempt(`${name} as a Buffer`, () => crypto.createPrivateKey(Buffer.from(text)));
  const type = label === "PRIVATE KEY" ? "pkcs8" : "sec1";
  const der = attempt(`${name} as DER`, () =>
    crypto.createPrivateKey({ key: Buffer.from(body, "base64"), format: "der", type }),
  );
  const pkcs8 = key.export({ format: "pem", type: "pkcs8" });
  console.log(name, crypto.createHash("sha256").update(pkcs8).digest("hex"));
  console.log(name, key.equals(der), key.equals(crypto.createPrivateKey(pkcs8)));
  if (name !== "three primes") {
    worksOrNamesTheType(`${name} public`, () => crypto.createPublicKey(key));
  }
  if (!/X448|DH|SM2|three/.test(name)) {
    const digest = /Ed448|SLH/.test(name) ? null : "sha256";
    worksOrNamesTheType(`${name} sign`, () => crypto.sign(digest, data, key));
    worksOrNamesTheType(`${name} sign text`, () => crypto.sign(digest, data, text));
  }
  if (key.asymmetricKeyType === "ec") {
    worksOrNamesTheType(`${name} sec1`, () => key.export({ format: "pem", type: "sec1" }));
  }
}
for (const [name, body] of Object.entries(encrypted)) {
  const key = pem("ENCRYPTED PRIVATE KEY", body);
  attempt(`${name} encrypted`, () => crypto.createPrivateKey({ key, passphrase: "right" }));
  attempt(`${name} wrong passphrase`, () => crypto.createPrivateKey({ key, passphrase: "wrong" }));
  attempt(`${name} no passphrase`, () => crypto.createPrivateKey(key));
}

// Well-formed DER that is no key of these types.
const der = (tag: number, ...parts: Uint8Array[]) => {
  const content = Buffer.concat(parts);
  return Buffer.concat([Buffer.from([tag, content.length]), content]);
};
const zero = Buffer.from([2, 1, 0]);
const pkcs8 = (oid: number[], key: Buffer) =>
  der(0x30, zero, der(0x30, der(6, Buffer.from(oid))), der(4, key));
const small = [105, 5, 5, 3, 5, 1, 1, 2].map((n) => Buffer.from([2, 1, n]));
const version = (n: number) => Buffer.from([2, 1, n]);
const p224 = der(0xa0, der(6, Buffer.from([0x2b, 0x81, 4, 0, 0x21])));
// OpenSSL reads the version inside a key and does not check most of them.
const versions: Record<string, [string, Buffer]> = {
  "RSA, version 5": ["RSA PRIVATE KEY", der(0x30, version(5), ...small)],
  "P-224, version 2": ["EC PRIVATE KEY", der(0x30, version(2), der(4, Buffer.alloc(28, 1)), p224)],
  "DSA, version 1": ["DSA PRIVATE KEY", der(0x30, version(1), ...small.slice(0, 5))],
  "RSA, version 1 with two primes": ["RSA PRIVATE KEY", der(0x30, version(1), ...small)],
};
for (const [name, [label, key]] of Object.entries(versions)) {
  attempt(name, () => crypto.createPrivateKey(pem(label, key.toString("base64"))));
}
const refused: Record<string, [string, Buffer]> = {
  "no key": ["PRIVATE KEY", der(0x30, zero, zero)],
  "unknown algorithm": ["PRIVATE KEY", pkcs8([0x2a, 3, 4, 5], der(4, Buffer.alloc(32, 1)))],
  "short Ed448": ["PRIVATE KEY", pkcs8([0x2b, 0x65, 0x71], der(4, Buffer.alloc(56, 1)))],
  "EC without a curve": [
    "PRIVATE KEY",
    pkcs8([0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1], der(0x30, Buffer.from([2, 1, 1]), der(4, Buffer.alloc(32, 1)))),
  ],
  "DSA without its key": ["DSA PRIVATE KEY", der(0x30, zero, zero, zero, zero, zero)],
};
for (const [name, [label, key]] of Object.entries(refused)) {
  attempt(name, () => crypto.createPrivateKey(pem(label, key.toString("base64"))));
}
