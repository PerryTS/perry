// createPublicKey and the calls that take a public key refuse a PEM that holds
// none, with OpenSSL's reason. The first PUBLIC KEY block decides.
import * as crypto from "node:crypto";

const show = (name: string, call: () => unknown) => {
  try {
    console.log(name, call());
  } catch (e: any) {
    console.log(name, e.name, e.code, e.message);
  }
};
const block = (label: string, body: string) => `-----BEGIN ${label}-----\n${body}\n-----END ${label}-----\n`;
const kind = (key: string) => () => {
  const made = crypto.createPublicKey(key);
  return made.type + " " + made.asymmetricKeyType;
};
const { publicKey, privateKey } = crypto.generateKeyPairSync("rsa", { modulusLength: 1024 });
const spki = publicKey.export({ type: "spki", format: "pem" }) as string;
const pkcs8 = privateKey.export({ type: "pkcs8", format: "pem" }) as string;

for (const label of ["PUBLIC KEY", "CERTIFICATE", "X509 CERTIFICATE", "TRUSTED CERTIFICATE", "RSA PUBLIC KEY", "PRIVATE KEY"]) {
  for (const body of ["AAAA", "MAA=", "MAMCAQE=", "AgEB", "MIIB", "MA==", "MAIwAA=="]) {
    show(`${label} ${body}`, kind(block(label, body)));
  }
  show(label + " before a public key", kind(block(label, "AAAA") + spki));
  show(label + " before a private key", kind(block(label, "AAAA") + pkcs8));
}
const relabel = (pem: string, label: string) => pem.replace(/(BEGIN|END) .*?-----/g, `$1 ${label}-----`);
show("spki as pkcs1", kind(relabel(spki, "RSA PUBLIC KEY")));
show("pkcs1 as spki", kind(relabel(publicKey.export({ type: "pkcs1", format: "pem" }) as string, "PUBLIC KEY")));
show("no base64", kind(block("PUBLIC KEY", "!!!!")));
show("no end", kind(spki.split("-----END")[0]));
show("cut", kind(spki.replace(/\n[^\n]+\n-----END/, "\n-----END")));
const data = Buffer.from("x");
const bad = block("PUBLIC KEY", "AAAA") + spki;
show("verify", () => crypto.verify("sha256", data, bad, data));
show("publicEncrypt", () => crypto.publicEncrypt(bad, data));
show("publicDecrypt", () => crypto.publicDecrypt(bad, data));
