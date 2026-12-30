// Serial numbers of any length and sign, and those that are no number. The
// certificates are built here: OpenSSL's command line does not make them.
import { X509Certificate, generateKeyPairSync } from "node:crypto";

const bytes = (tag: number, ...parts: Uint8Array[]) => {
  const content = Buffer.concat(parts);
  const size = content.length;
  const length = size < 128 ? [size] : size < 256 ? [0x81, size] : [0x82, size >> 8, size & 255];
  return Buffer.concat([Buffer.from([tag, ...length]), content]);
};
const sequence = (...parts: Uint8Array[]) => bytes(0x30, ...parts);
const oid = (name: string) => {
  const [first, second, ...rest] = name.split(".").map(Number);
  const content = [first * 40 + second];
  for (const part of rest) {
    const digits = [part & 127];
    for (let left = Math.floor(part / 128); left > 0; left = Math.floor(left / 128)) {
      digits.unshift((left & 127) | 128);
    }
    content.push(...digits);
  }
  return bytes(6, Buffer.from(content));
};
const name = sequence(bytes(0x31, sequence(oid("2.5.4.3"), bytes(0x0c, Buffer.from("Same")))));
const dates = sequence(
  bytes(0x17, Buffer.from("200101000000Z")),
  bytes(0x17, Buffer.from("400101000000Z")),
);
const sha256WithRsa = "1.2.840.113549.1.1.11";
const key = generateKeyPairSync("rsa", { modulusLength: 2048 }).publicKey;
const build = (serial: Uint8Array) => {
  const algorithm = sequence(oid(sha256WithRsa), bytes(5));
  const tbs = sequence(
    bytes(0xa0, bytes(2, Buffer.from([2]))),
    bytes(2, serial),
    algorithm,
    name,
    dates,
    name,
    key.export({ type: "spki", format: "der" }),
  );
  return new X509Certificate(sequence(tbs, algorithm, bytes(3, Buffer.alloc(257))));
};
const show = (label: string, run: () => unknown) => {
  try {
    console.log(label, "|", run());
  } catch (error: any) {
    console.log(label, "|", error.name);
  }
};

const serials: [string, Uint8Array][] = [
  ["zero", Buffer.from([0])],
  ["padded zero", Buffer.from([0, 0])],
  ["padded", Buffer.from([0, 1])],
  ["high bit", Buffer.from([0, 0x80])],
  ["negative", Buffer.from([0x80])],
  ["minus one", Buffer.from([0xff])],
  ["negative of 21 bytes", Buffer.alloc(21, 0x81)],
  ["padded negative", Buffer.from([0xff, 0xff])],
  ["empty", Buffer.alloc(0)],
  ["4000 bytes", Buffer.alloc(4000, 0x17)],
];
for (const [label, serial] of serials) {
  show(label, () => {
    const cert = build(serial);
    const text = cert.serialNumber;
    const same = cert.toLegacyObject().serialNumber === text;
    return [text.length, text.slice(0, 44), same].join(" ");
  });
}
