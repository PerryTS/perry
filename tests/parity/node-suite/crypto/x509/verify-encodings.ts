// Certificates whose bytes are not those a DER encoder would write again, and
// ones that name two signature algorithms.
import { X509Certificate, createHash, createPublicKey, generateKeyPairSync, sign } from "node:crypto";

const hex = (text: string) => Buffer.from(text, "hex");
function tlv(tag: number, ...parts: Buffer[]) {
  const content = Buffer.concat(parts);
  const size = content.length;
  const head = size < 128 ? [tag, size] : size < 256 ? [tag, 0x81, size] : [tag, 0x82, size >> 8, size & 255];
  return Buffer.concat([Buffer.from(head), content]);
}
const seq = (...parts: Buffer[]) => tlv(0x30, ...parts);

const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const spki = createPublicKey(publicKey.export({ type: "spki", format: "pem" })).export({ type: "spki", format: "der" });
const oid = (last: string) => hex("06092a864886f70d0101" + last);
const SHA256 = seq(oid("0b"), hex("0500"));
const name = seq(tlv(0x31, seq(hex("0603550403"), tlv(0x0c, Buffer.from("encodings")))));
const validity = seq(tlv(0x17, Buffer.from("260101000000Z")), tlv(0x17, Buffer.from("460101000000Z")));

const V3 = hex("a003020102");
const usage = tlv(0x04, hex("03020284"));
const USAGE = hex("0603551d0f");
const plain = seq(USAGE, usage);
const written = seq(USAGE, hex("010100"), usage);
const critical = seq(USAGE, hex("0101ff"), usage);

const signedPart = (version: Buffer, algorithm: Buffer, extension?: Buffer) =>
  seq(version, hex("020101"), algorithm, name, validity, name, spki,
    ...(extension ? [tlv(0xa3, seq(extension))] : []));
const certificate = (part: Buffer, algorithm: Buffer, signature: Buffer) =>
  seq(part, algorithm, tlv(0x03, hex("00"), signature));

function show(label: string, der: Buffer) {
  let cert: X509Certificate;
  try {
    cert = new X509Certificate(der);
  } catch (error: any) {
    console.log(label, error.name);
    return;
  }
  const colons = (hash: string) =>
    createHash(hash).update(der).digest("hex").toUpperCase().match(/../g)!.join(":");
  const base64 = cert.toString().split("\n").slice(1, -2).join("");
  console.log(
    label,
    cert.verify(publicKey),
    cert.verify(cert.publicKey),
    Buffer.from(cert.raw).equals(der),
    cert.fingerprint === colons("sha1"),
    cert.fingerprint256 === colons("sha256"),
    cert.fingerprint512 === colons("sha512"),
    Buffer.from(base64, "base64").equals(der),
    Buffer.from(cert.toLegacyObject().raw).equals(der),
  );
  const pem = `-----BEGIN CERTIFICATE-----\n${der.toString("base64").replace(/.{64}/g, "$&\n")}\n-----END CERTIFICATE-----\n`;
  const fromPem = new X509Certificate(pem);
  console.log("  PEM", fromPem.verify(publicKey), fromPem.fingerprint256 === cert.fingerprint256);
  const more = new X509Certificate(Buffer.concat([der, hex("0500")]));
  console.log("  more bytes", more.verify(publicKey), Buffer.from(more.raw).equals(der));
}

const shapes: [string, Buffer][] = [
  ["default left out", signedPart(V3, SHA256, plain)],
  ["default written", signedPart(V3, SHA256, written)],
  ["critical", signedPart(V3, SHA256, critical)],
];
for (const [signedAs, part] of shapes) {
  const signature = sign("sha256", part, privateKey);
  for (const [shownAs, other] of shapes) {
    show(`signed ${signedAs}, shown ${shownAs}:`, certificate(other, SHA256, signature));
  }
}

const part = shapes[0][1];
const signature = sign("sha256", part, privateKey);
show("SHA-256 outside:", certificate(part, SHA256, signature));
show("no parameters outside:", certificate(part, seq(oid("0b")), signature));
show("an octet string outside:", certificate(part, seq(oid("0b"), hex("0400")), signature));
show("SHA-512 outside:", certificate(part, seq(oid("0d"), hex("0500")), signature));
show("RSA encryption outside:", certificate(part, seq(oid("01"), hex("0500")), signature));
const inner = signedPart(V3, seq(oid("0d"), hex("0500")), plain);
show("SHA-512 inside:", certificate(inner, SHA256, sign("sha256", inner, privateKey)));

const subject = new X509Certificate(certificate(shapes[1][1], SHA256, sign("sha256", shapes[1][1], privateKey)));
console.log("checkIssued", subject.checkIssued(subject));
// It does not compare the two algorithms.
const differs = new X509Certificate(certificate(part, seq(oid("0b"), hex("0400")), signature));
console.log("checkIssued, an octet string outside", differs.checkIssued(subject));
