// Encrypted private keys that OpenSSL wrote, and changed `Proc-Type` and
// `DEK-Info` lines. The passphrase of all of them is "secret".
import * as crypto from "node:crypto";

const plain = `-----BEGIN EC PRIVATE KEY-----
MHcCAQEEIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHoAoGCCqGSM49
AwEHoUQDQgAEHhhTL9R1TALzBB2cdc6zO4P/2BrHzk/ogsyxyYvFiW6kbDEcTi/0
DdlqNlPm5FRF0y3+SG7O11x6kMahiIHAow==
-----END EC PRIVATE KEY-----`;
const written: Record<string, string> = {
  "sec1 aes-128-cbc": `-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: AES-128-CBC,EBBE28962B2A1AC08D5C5B8199F82207

6KuSK4HG5Ds+q26uBW8q2ewdq16TBRI6JgH3f+a0fgJy6IJ31H0BBPXyUalCqCAy
7Jj7L6lqO+BklsgpBwdoicK8YCaV3ZICb/8dnQw/QDbYrpjM9T+DnuHFid15EvYN
+QHyUkTx7iyhjhrM3k6w5pe/dHex4QYKWbbJqus8RRU=
-----END EC PRIVATE KEY-----`,
  "sec1 aes-192-cbc": `-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: AES-192-CBC,8E00F8592E871941E653E883DF53426B

Tli3wwpuadEYHiZS3ijXQMNFaSm13Ht2o4YY50pk2xpLfz5mkTKH/WhbRbcuyHuQ
IA/Rkv6/luTinMcPHqaIUwZ4VNVy0EE+xe9+zbg+N21nLlbCLSvePd+KayMF21Z/
sGDRZgHMj86xrIgjTA6itwhIGnOEynQU78VsrnfQvrY=
-----END EC PRIVATE KEY-----`,
  "sec1 aes-256-cbc": `-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: AES-256-CBC,B8E39DEED0F7B9E9C1343F9F262C0F9B

5l2CroNTDEs+w887Gl0Ucxfc0xY7KOAqvHUneM3cnKl3nKIEPNpwBQJlXCfmIP7M
6DrKvvI1mohHCnLLeaqCxAsEyZOL4v/ONdT9cpFOcd7+J0gJsOXR0hxxzxDHf8tc
yV1JJXrY3FEQTp6BP/FrZ0qH16zTBZ4gFKl/O4PM8vg=
-----END EC PRIVATE KEY-----`,
  "sec1 des-ede3-cbc": `-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: DES-EDE3-CBC,7F796D630412CBBD

fmbQytH5+zq4dt2NvMqTusIshLp1iE6AWQ9nflbW0o0dVYyBrff6ha9tftIvxPvU
gBeuSmjhcLnsyYH2ehAoPnx8u8K5qCVSGMBTmXp/7hSM6RiypKX/8aVaFX4L0oAY
v8SYvAJCTp45Y+ax4zFHaSi6DrkBcuq6hnw09VnWTXA=
-----END EC PRIVATE KEY-----`,
  "pkcs8 aes-128-cbc": `-----BEGIN ENCRYPTED PRIVATE KEY-----
MIH0MF8GCSqGSIb3DQEFDTBSMDEGCSqGSIb3DQEFDDAkBBC2KnzE+r929uVX9Wdj
UeYaAgIIADAMBggqhkiG9w0CCQUAMB0GCWCGSAFlAwQBAgQQVKHeRFYYnm4HQaeg
T2PrWwSBkFzuUT9inD1oe5rIYJvs0KYBEAp7uU0alCB5N+cp/fYG6H5eAKl+rH2y
GEYEtKLevUDFA9/XwVL9DnoLxHaCUl+kb005d9qGAOwYULYepZKQ0Lg6/r6cSxxK
qCShtZP8jhaQnT4RnOw09i1O1mV79ZofPJ3S7gAiFhE/kIk/k/SA6+28/Iqj4ezv
Em7WqsY62Q==
-----END ENCRYPTED PRIVATE KEY-----`,
  "pkcs8 des-ede3-cbc": `-----BEGIN ENCRYPTED PRIVATE KEY-----
MIHrMFYGCSqGSIb3DQEFDTBJMDEGCSqGSIb3DQEFDDAkBBB/z6Krb5PIl9+HeEcf
lfFqAgIIADAMBggqhkiG9w0CCQUAMBQGCCqGSIb3DQMHBAgiPNMgiaXsxwSBkEah
MTcw1o6apNkK8DPIlhoaWT2JqVMcOhKjP8tDpT8q5KbJF4mGJtjdBe6PnvQxabUr
Ubx4vu9yqIRPbgRkDjye4rq0kFi9NCId6xa77qV1VqJNo9Xy8dHy2nMMcVDHN/UH
nfPFYl6szoIZbTk0TENXr8D5QctbhelFoaH2BCwmNBWV9JQZ4kLv0LElIhUH+Q==
-----END ENCRYPTED PRIVATE KEY-----`,
  "pkcs8 HMAC-SHA1": `-----BEGIN ENCRYPTED PRIVATE KEY-----
MIHmMFEGCSqGSIb3DQEFDTBEMCMGCSqGSIb3DQEFDDAWBBDISLwO8rKmfmASHVrQ
ofbKAgIIADAdBglghkgBZQMEASoEEMf+5M2/GjBQPL7NiMWHE0UEgZCNovyUYyg7
IxRj5toM/Y9VGNXKgGN/KTC0yBRbiRW4xp6hfFJ3MydaPy2sXSTKJF/Sy1eqb209
tqDeBJi+s2nUrQeZuLoQgBYQWTMwRKUu/wTrezHRJzv00o0hAiRzEfz3Jckcf+Di
KBHRiOJUEh+q82+xwyi06k+eT8VNXGOD7G7+Mgpp43pTUfvrt67QbCE=
-----END ENCRYPTED PRIVATE KEY-----`,
};

const expected = crypto.createPrivateKey(plain);
const publicKey = crypto.createPublicKey(plain);
function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}
const opens = (key: string, passphrase?: string) => crypto.createPrivateKey({ key, passphrase }).equals(expected);

for (const [name, pem] of Object.entries(written)) {
  attempt(name, () => opens(pem, "secret"));
  attempt(`${name}, public`, () => crypto.createPublicKey({ key: pem, passphrase: "secret" }).equals(publicKey));
  attempt(`${name}, bytes`, () => crypto.createPrivateKey({ key: Buffer.from(pem), passphrase: Buffer.from("secret") }).equals(expected));
}

const pem = written["sec1 aes-128-cbc"];
attempt("wrong passphrase", () => opens(pem, "other"));
attempt("empty passphrase", () => opens(pem, ""));
attempt("no passphrase", () => opens(pem));
attempt("no passphrase, public", () => crypto.createPublicKey(pem));

const [begin, kind, info, , ...body] = pem.split("\n");
const iv = info.split(",")[1];
const withHeaders = (...headers: string[]) => [begin, ...headers, "", ...body].join("\n");
const texts: Record<string, string> = {
  "unknown cipher": withHeaders(kind, `DEK-Info: NOPE,${iv}`),
  "no IV": withHeaders(kind, "DEK-Info: AES-128-CBC"),
  "empty IV": withHeaders(kind, "DEK-Info: AES-128-CBC,"),
  "short IV": withHeaders(kind, info.slice(0, -2)),
  "IV that is not hex": withHeaders(kind, `DEK-Info: AES-128-CBC,zz${iv.slice(2)}`),
  "blank before the IV": withHeaders(kind, `DEK-Info: AES-128-CBC, ${iv}`),
  "long IV": withHeaders(kind, info + "00"),
  "lower case": withHeaders(kind, info.replace("AES-128-CBC", "aes-128-cbc").replace(iv, iv.toLowerCase())),
  "blank at the end": withHeaders(kind, info + " "),
  "two blanks before the cipher": withHeaders(kind, info.replace(": ", ":  ")),
  "one more header": withHeaders(kind, info, "Comment: a"),
  "MIC-ONLY": withHeaders("Proc-Type: 4,MIC-ONLY", info),
  "version 3": withHeaders("Proc-Type: 3,ENCRYPTED", info),
  "no DEK-Info": withHeaders(kind),
  "DEK-Info first": withHeaders(info, kind),
  "CRLF": pem.replaceAll("\n", "\r\n"),
  "text around it": `words\n${pem}\nwords\n`,
  "no empty line": [begin, kind, info, ...body].join("\n"),
  "a plain key after it": `${pem}\n${plain}\n`,
};
for (const [name, text] of Object.entries(texts)) attempt(name, () => opens(text, "secret"));

const other = crypto.generateKeyPairSync("ed25519").publicKey;
const both = `${pem}\n${other.export({ type: "spki", format: "pem" })}`;
attempt("a public key after it", () => crypto.createPublicKey({ key: both, passphrase: "secret" }).equals(other));
