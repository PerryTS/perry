// createPrivateKey() finds the private key between other blocks and text, and
// reads base64 in lines of any length.
import * as crypto from "node:crypto";
import * as fs from "node:fs";
import * as tls from "node:tls";
import { join } from "node:path";

const p256 = () => crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const rsa = () => crypto.generateKeyPairSync("rsa", { modulusLength: 1024 });
const edwards = () => crypto.generateKeyPairSync("ed25519");
const kinds: [string, () => any, string][] = [
  ["EC", p256, "sec1"],
  ["EC", p256, "pkcs8"],
  ["RSA", rsa, "pkcs1"],
  ["RSA", rsa, "pkcs8"],
  ["Ed25519", edwards, "pkcs8"],
];
const fixtures = join(import.meta.dirname, "../../tls/fixtures");
const certificate = fs.readFileSync(join(fixtures, "localhost-cert.pem"), "utf8");
const parameters = "-----BEGIN EC PARAMETERS-----\nBggqhkjOPQMBBw==\n-----END EC PARAMETERS-----\n";

function forms(key: string, publicPem: string): Record<string, string> {
  const lines = key.trimEnd().split("\n");
  const begin = lines[0];
  const end = lines[lines.length - 1];
  const body = lines.slice(1, -1);
  const block = (data: string[]) => [begin, ...data, end, ""].join("\n");
  const wide = body.join("").match(/.{1,76}/g)!;
  return {
    plain: key,
    "EC PARAMETERS before": parameters + key,
    "certificate before": certificate + key,
    "certificate after": key + certificate,
    "public key before": publicPem + key,
    "Bag Attributes": `Bag Attributes\n    friendlyName: a\nKey Attributes: <No Attributes>\n${key}`,
    "text after": `${key}text\n`,
    "one line": block([body.join("")]),
    "76 columns": block(wide),
    "CR LF": key.replaceAll("\n", "\r\n"),
    "spaces around lines": block(body.map((line) => `  ${line}  `)),
    "byte order mark": `\ufeff${key}`,
    "a header": block(["Name: a", "", ...body]),
    // After a header only full lines of 64 characters and a shorter last one.
    "a header, 76 columns": block(["Name: a", "", ...wide]),
    "a header, 76 columns, a key after": block(["Name: a", "", ...wide]) + key,
    "a header, a short line": block(["Name: a", "", body[0].slice(0, 32), body[0].slice(32), ...body.slice(1)]),
    "an unreadable key before": block(["zzzz"]) + key,
    "an empty line inside": block([body[0].slice(0, 8), "", body[0].slice(8), ...body.slice(1)]),
    "text in the first line": key.replace(begin, `${begin} text`),
    "no end": key.replace(end, ""),
    "another end": key.replace(end, "-----END X-----"),
    "all in one line": key.replaceAll("\n", ""),
    "an unreadable key": certificate + block(["zzzz"]),
  };
}
function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

for (const [kind, generate, type] of kinds) {
  const { privateKey, publicKey } = generate();
  const other = generate();
  const encode = (pair: any) => pair.privateKey.export({ format: "pem", type });
  const publicPem = publicKey.export({ format: "pem", type: "spki" });
  const key = encode({ privateKey });
  for (const [form, text] of Object.entries(forms(key, publicPem))) {
    attempt(`${kind} ${type}, ${form}`, () => {
      const read = crypto.createPublicKey(crypto.createPrivateKey(text));
      return `${read.equals(publicKey)} ${read.equals(other.publicKey)}`;
    });
  }
  attempt(`${kind} ${type}, two keys`, () =>
    crypto.createPublicKey(crypto.createPrivateKey(key + encode(other))).equals(publicKey),
  );
  // A Buffer that is not UTF-8: the name has a Latin-1 letter.
  const latin1 = (text: string) => Buffer.from(text, "latin1");
  const bytes: Record<string, Buffer> = {
    "Latin-1 before": Buffer.concat([latin1("friendlyName: caf\xe9\n"), Buffer.from(key)]),
    "Latin-1 after": Buffer.concat([Buffer.from(key), latin1("caf\xe9\n")]),
    "Latin-1 inside": latin1(key.replace("\n", "\n\xe9")),
  };
  for (const [form, buffer] of Object.entries(bytes)) {
    attempt(`${kind} ${type}, ${form}`, () =>
      crypto.createPublicKey(crypto.createPrivateKey(buffer)).equals(publicKey),
    );
  }
  const algorithm = kind === "Ed25519" ? null : "sha256";
  attempt(`${kind} ${type}, sign with the text`, () => {
    const signature = crypto.sign(algorithm, Buffer.from("a"), certificate + key);
    return crypto.verify(algorithm, Buffer.from("a"), publicKey, signature);
  });
}

// Encrypted once: a wrong passphrase gives another error for some salts.
const encrypted = `-----BEGIN ENCRYPTED PRIVATE KEY-----
MIIC5TBfBgkqhkiG9w0BBQ0wUjAxBgkqhkiG9w0BBQwwJAQQOTTGg/c0aJvDSJ1h
f3aGcQICCAAwDAYIKoZIhvcNAgkFADAdBglghkgBZQMEASoEEAKk3fSxzApaResu
S6kXWsQEggKAIAct4uZfzMiCFE+GiMRl+SMSCZqEuC0PDoxAV+c9cn2FBGR06hsj
TnVl0eXKG7gEeGs0K+wzDL0Nyqt4h96H3LgCe7r/j256fvhpn5oUu871q1ocy8Um
eMVSb088825CNFqn/gzhPixBw4XkP0fQu6rywe2Mxt/2+slAJLejww8S48FH3mn8
Ppre/G4KTweIni67895ZcQ3sVZXI86rls4O0QDOQDgQ3caXAoTgolUx4yl6mqpBi
CJLtt22qTQQgtjiV0KotC0TaC1UHZB3ut1KgMbkgpiTnB5xrJtuzt5jJlZGqlvej
XeTjsI8/apqpPsDRXiw0IkVjDJVPr013EtcG/kfI+TvZC7R2ronOWiXR8olxn7Hk
YbGih/jEMsjh5yyF/3/wg4uCfTAvy4kQvWlH5GrxlsJdRUlVwX65/nFxGuA4QD65
bFTUn+0GDPJSS4m43Xrd65oAl0U4bcDtEKejEqEy8NunZrHZ52fZiEev7ygIuCV0
a2hCWn86cTM88mTYUe7cR9Owi4h3g6z3+0gJimO8FXHYiVLtpSN/zGVrqEk/EKsu
bCyKmKxyWLtfZBWMyuNCZVGLcncl8IMEinfADeKsehs7Y0dLhMO+2h2cMqmXhjZw
DMMGqzAJMjmr9MKiechoQJIgTshnt1CATgWLoVWLDV4+RU3s61D+Wwy7RS3yegLx
A+zzWNVoNE+2itYEAsYk2MmimASBAyQkoGNH/dt865qCwezkdjnzVIIdHxqxW8+i
29ccmxiZJBrnlmzDX4k9fb2/Ak1w6OHx7Oh81Bscvk7SuzGHaYT/Zr7smiXn1c6l
mF5NPTytYFd1psj9NgC8gErX2KcWmGJEaA==
-----END ENCRYPTED PRIVATE KEY-----
`;
for (const passphrase of ["p", "q", undefined]) {
  attempt(`encrypted, passphrase ${passphrase}`, () =>
    crypto.createPrivateKey({ key: certificate + encrypted, passphrase }).asymmetricKeyType,
  );
}

// A key that needs a passphrase is never passed over for the next one.
const [first, second] = [rsa(), rsa()];
const plain = second.privateKey.export({ format: "pem", type: "pkcs1" });
const lines = first.privateKey.export({ format: "pem", type: "pkcs1" }).split("\n");
const headers = ["Proc-Type: 4,ENCRYPTED", "DEK-Info: AES-128-CBC,00112233445566778899AABBCCDDEEFF", ""];
const withHeaders = [lines[0], ...headers, ...lines.slice(1)].join("\n");
const isSecond = (key: any) => crypto.createPublicKey(crypto.createPrivateKey(key)).equals(second.publicKey);
attempt("Proc-Type", () => isSecond(withHeaders));
attempt("Proc-Type, then a plain key", () => isSecond(withHeaders + plain));
const withoutCipher = [lines[0], headers[0], "", ...lines.slice(1)].join("\n");
attempt("Proc-Type without DEK-Info", () => isSecond(withoutCipher));
attempt("Proc-Type without DEK-Info, then a plain key", () => isSecond(withoutCipher + plain));
attempt("a plain key, then Proc-Type", () => isSecond(plain + withHeaders));
attempt("Proc-Type, then a plain key, passphrase", () => {
  try {
    return isSecond({ key: withHeaders + plain, passphrase: "p" });
  } catch {
    // The content is not encrypted, so that no passphrase opens it.
    return false;
  }
});

// Up to 10 characters of headers are skipped. A block with more is refused, and no
// later key is used in its place.
for (const header of ["Name a", "123456789", "1234567890", "a\nb", "Comment: a", "DEK-Info: a"]) {
  const block = [lines[0], header, "", ...lines.slice(1)].join("\n");
  const name = `header ${JSON.stringify(header)}`;
  attempt(name, () => isSecond(block));
  attempt(`${name}, then another key`, () => isSecond(block + plain));
  attempt(`${name}, base64 with an error, then another key`, () => isSecond(block.replace(lines[1], "*") + plain));
}

attempt("headers only, then another key", () => isSecond([...lines.slice(0, -2), "", ...lines.slice(-2)].join("\n") + plain));

// Many blocks without an end take no longer than one.
const begin = "-----BEGIN PRIVATE KEY-----\n";
const started = Date.now();
const type = (key: string) => crypto.createPrivateKey(key).type;
attempt("20000 first lines", () => type(`${begin.repeat(20000)}-----END PRIVATE KEY-----\n`));
attempt("20000 first lines, then a key", () => type(begin.repeat(20000) + plain));
console.log("quick", Date.now() - started < 5000);

// A server starts with such a key.
const file = fs.readFileSync(join(fixtures, "localhost-key.pem"), "utf8");
for (const form of ["certificate before", "text after", "one line"]) {
  const key = crypto.createPrivateKey(forms(file, "")[form]).export({ format: "pem", type: "pkcs8" });
  await new Promise<void>((done) => {
    const server = tls.createServer({ key, cert: certificate }, (socket) => socket.end("hello"));
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address() as any;
      const client = tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false });
      client.on("data", (data) => console.log(`tls, ${form}`, data.toString()));
      client.on("close", () => server.close(() => done()));
    });
  });
}
