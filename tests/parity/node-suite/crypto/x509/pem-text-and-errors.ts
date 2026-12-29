// What the X509Certificate constructor reads: a certificate after text, other
// blocks or a byte order mark, under each of its labels, and DER with bytes after
// it. What it refuses throws an error with OpenSSL's code.
import { X509Certificate } from "node:crypto";

const pem = `-----BEGIN CERTIFICATE-----
MIIC4jCCAcqgAwIBAgIUR0MRE8aTw4mEYhuUWKz1equ768AwDQYJKoZIhvcNAQEL
BQAwETEPMA0GA1UEAwwGYS50ZXN0MB4XDTI2MTIyODIxNTIxNloXDTM2MTIyNTIx
NTIxNlowETEPMA0GA1UEAwwGYS50ZXN0MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A
MIIBCgKCAQEAuurV5GcUafKTmSX93Aawwa7ZQsU3GeponIz/nWZT8FcLHPgMDxc2
GCQ1UTxZ6uzXYrbAymPtRJI1D9BO98FXVAOPeX38DFXJBn8zT5TLJmTWwlqUbppv
xsu/N832yky/vntCkkxiQqAiq9jg/SYlNyWx2u+ADop14E+CSOSdHxYbY/EVs/cm
O4b8jkg4/jJSWszPaX3UjXKh35d4iSNW2DPkXBX3rZHlZ5BPevTYjK3xHiYAalu1
Tfk74Pbt4p8WHoAuUz1MolRb7udIdxFKObT7HAOmVT2XwzoVdfh1F15axQS+IkQc
wR4vZ/HJ6yM0BmE5BZqJaMRVIJVP+FrhtwIDAQABozIwMDAdBgNVHQ4EFgQUKAtp
AUlpI4mL0TBl7izhXFH6QOcwDwYDVR0TAQH/BAUwAwEB/zANBgkqhkiG9w0BAQsF
AAOCAQEASwaBhrVAXbJ3NEUPjw2junJ8N26nQckiC+/i6pDtxTIkFTS2KIl+F/ot
t+bg+hWknXGfZVSNDVsTrEdpmWs3cIR9tJokNuPdaViYSsX5ASsYyG6aXjQS5zoQ
/YIvQVHYoSanFKwLsJD0i5ib01dIVvt4GWGy2haFC2YeF3DAt+9TaCjOZ3XGp0Jx
bK1+FfKoEesyBVFXFTH07LZbZC36kD2dwGDmuk9vhdTwavETVAALyE9Lx2Hobs6Z
0zpDksEtsfu0pCMXq5mDgyy6uPp3DIfx0YLtvN2KDoLzsOs/a0uPaoQbERip0gcs
lkXOMmpdMsNYy4lLOPrGmsoN+u3xlQ==
-----END CERTIFICATE-----
`;
const der = Buffer.from(pem.replace(/-----.*-----|\n/g, ""), "base64");
const begin = "-----BEGIN CERTIFICATE-----\n";
const end = "-----END CERTIFICATE-----\n";
const block = (content: Uint8Array, label = "CERTIFICATE") =>
  `-----BEGIN ${label}-----\n${Buffer.from(content).toString("base64").replace(/.{64}(?=.)/g, "$&\n")}\n-----END ${label}-----\n`;
// A type, `openssl x509 -text`, and what `openssl s_client -showcerts` prints.
const text = "Certificate:\n    Data:\n        Version: 3 (0x2)\n        Subject: CN=a.test\n";
const chain = "Certificate chain\n 0 s:CN=a.test\n   i:CN=a.test\n";
const encryptedKey = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,00\n\nAAAA\n-----END RSA PRIVATE KEY-----\n";

const base64 = der.toString("base64");
const lines = (width: number) => base64.replace(new RegExp(`.{${width}}(?=.)`, "g"), "$&\n") + "\n";
const header = (text: string) => pem.replace("-----\n", `-----\n${text}\n`);
/** The certificate with `hex`, its trust settings, after it. */
const trusted = (hex: string) => block(Buffer.concat([der, Buffer.from(hex, "hex")]), "TRUSTED CERTIFICATE");

const inputs: Record<string, string | Uint8Array> = {
  "PEM": pem,
  "PEM bytes": Buffer.from(pem),
  "DER": der,
  "text before": text + pem,
  "text before, as bytes": Buffer.from(text + pem),
  "text of a chain": chain + pem + "---\n",
  "text after": pem + "some text\n",
  "empty lines before": "\n\n" + pem,
  "byte order mark": "\ufeff" + pem,
  "CRLF": pem.replace(/\n/g, "\r\n"),
  "no final newline": pem.trimEnd(),
  "one line of base64": begin + der.toString("base64") + "\n" + end,
  "spaces around lines": pem.replace(/\n(?=[^-])/g, " \n  "),
  "X509 CERTIFICATE": block(der, "X509 CERTIFICATE"),
  "TRUSTED CERTIFICATE": block(Buffer.concat([der, Buffer.from([0x30, 0])]), "TRUSTED CERTIFICATE"),
  "other block before": block(Buffer.from("other"), "X") + pem,
  "unused bits set in a block before": "-----BEGIN X-----\nMAB=\n-----END X-----\n" + pem,
  "unused bits set in the certificate": pem.replace("lQ==", "lf=="),
  "encrypted key before": encryptedKey + pem,
  "indented block before": " " + begin + "AAAA\n" + pem,
  "DER with bytes after": Buffer.concat([der, Buffer.from([1, 2])]),
  "DER with a bad block after": Buffer.concat([der, Buffer.from("\n" + begin + "AAAA\n" + end)]),
  "control characters after BEGIN": pem.replace("-----\n", "-----\0\x01\v\n"),
  "control character after a line": pem.replace(/(\n.+)\n/, "$1\0\n"),
  "empty line first": begin + "\n" + lines(64) + end,
  "lines of 253": begin + lines(253) + end,
  "lines of 254": begin + lines(254) + end,
  "lines of 300": begin + lines(300) + end,
  "254 characters before BEGIN": "a".repeat(254) + pem,
  "trust settings": trusted("301430050603550403a0050603550403" + "0c0161" + "040102"),
  "trust settings and more": trusted("30003000"),
  "trust settings, an algorithm": trusted("300ba1093007060355040a0500"),

  "no certificate": "not a cert",
  "no certificate, bytes": Buffer.from("not a cert"),
  "empty": "",
  "text on the line of BEGIN": "x " + pem,
  "all on one line": pem.replace(/\n/g, ""),
  "other label": block(der, "NOPE"),
  "no END": pem.slice(0, pem.indexOf("-----END")),
  "BEGIN only": begin,
  "other END": pem.replace("END CERTIFICATE", "END PRIVATE KEY"),
  "no base64": begin + "@@@@\n" + end,
  "no base64, then a certificate": begin + "@@@@\n" + end + pem,
  "bad base64 in a block before": "-----BEGIN X-----\nMA@=\n-----END X-----\n" + pem,
  "wrong padding": begin + "AAA\n" + end,
  "empty block": begin + end,
  "headers": pem.replace("-----\n", "-----\nName: value\n\n"),
  "not a SEQUENCE": block(Buffer.from([2, 1, 1])),
  "half of the certificate": block(der.subarray(0, 300)),
  "bytes after it in the block": block(Buffer.concat([der, Buffer.from([1, 2])])),
  "half of the DER": der.subarray(0, 300),
  "short DER": Buffer.from([0x30, 3, 1, 2, 3]),
  "form feed in the base64": pem.replace("MII", "MI\fI"),
  "empty block before": "-----BEGIN X-----\n-----END X-----\n" + pem,
  "two empty lines first": begin + "\n\n" + lines(64) + end,
  "empty line first, lines of 60": begin + "\n" + lines(60) + end,
  "empty line first, lines of 65": begin + "\n" + lines(65) + end,
  "empty line last": begin + lines(64) + "\n" + end,
  "header without an empty line": begin + "Name: value\n" + lines(64) + end,
  "header Proc-Type": header("Proc-Type:\n"),
  "header MIC-ONLY": header("Proc-Type: 4,MIC-ONLY\n"),
  "header ENCRYPTED": header("Proc-Type: 4,ENCRYPTED\n"),
  "header with an unknown cipher": header("Proc-Type: 4,ENCRYPTED\nDEK-Info: NOPE,00\n"),
  "255 characters before BEGIN": "a".repeat(255) + pem,
  "short block on one line": "-----BEGIN CERTIFICATE-----AAAA-----END CERTIFICATE-----\n" + pem,
  "trust settings, cut": trusted("300107"),
  "trust settings, too long": trusted("3005"),
  "trust settings, a number": trusted("3003020105"),
  "trust settings, wrong order": trusted("300404000c00"),
  "trust settings, no SEQUENCE": trusted("0400"),
  "trust settings, empty OID": trusted("300430020600"),
  "trust settings, cut OID": trusted("300530030601ff"),
  "trust settings, OID with a zero first": trusted("3006300406028001"),
  "trust settings, rejected use with an empty OID": trusted("3004a0020600"),
  "trust settings, empty algorithm": trusted("3004a1023000"),
  "trust settings, algorithm without an OID": trusted("3006a10430020500"),
  "trust settings, algorithm with two parameters": trusted("300da10b3009060355040a05000500"),
  "text before DER": Buffer.concat([Buffer.from("x\n"), der]),
};

for (const [label, input] of Object.entries(inputs)) {
  try {
    const certificate = new X509Certificate(input);
    console.log(label, "ok", certificate.subject, certificate.raw.equals(der));
  } catch (error: any) {
    const { name, code, library, reason, message } = error;
    console.log(label, name, code, library, reason, message, Object.keys(error).join());
  }
}
