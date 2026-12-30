// checkIssued() for certificates that OpenSSL's command line does not make: a
// signature algorithm that names no signature, and a proxy certificate. They are
// built here, and their signature is not valid: checkIssued() does not read it.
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
const extension = (id: string, value: Uint8Array) => sequence(oid(id), bytes(4, value));
const keyUsage = (bits: number, unused: number) =>
  extension("2.5.29.15", bytes(3, Buffer.from([unused, bits])));

const sha256WithRsa = "1.2.840.113549.1.1.11";
const keys = {
  rsa: generateKeyPairSync("rsa", { modulusLength: 2048 }).publicKey,
  ec: generateKeyPairSync("ec", { namedCurve: "P-256" }).publicKey,
  ed25519: generateKeyPairSync("ed25519").publicKey,
};
type Parts = { key?: keyof typeof keys; signature?: string; serial?: Uint8Array; extensions?: Uint8Array[] };
const build = ({ key = "rsa", signature = sha256WithRsa, serial = Buffer.from([1]), extensions = [] }: Parts) => {
  const algorithm = sequence(oid(signature), bytes(5));
  const tbs = sequence(
    bytes(0xa0, bytes(2, Buffer.from([2]))),
    bytes(2, serial),
    algorithm,
    name,
    dates,
    name,
    keys[key].export({ type: "spki", format: "der" }),
    ...(extensions.length > 0 ? [bytes(0xa3, sequence(...extensions))] : []),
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

const issuers = Object.keys(keys).map((key) => [key, build({ key: key as keyof typeof keys })] as const);
const signatures = [
  ...Array.from({ length: 17 }, (_, index) => `1.2.840.113549.1.1.${index}`),
  "1.2.840.10045.2.1", "1.2.840.10045.4.1", "1.2.840.10045.4.2", "1.2.840.10045.4.3",
  "1.2.840.10045.4.3.1", "1.2.840.10045.4.3.2", "1.2.840.10045.4.3.3", "1.2.840.10045.4.3.4", "1.2.840.10045.4.3.5",
  ...Array.from({ length: 16 }, (_, index) => `2.16.840.1.101.3.4.3.${index + 1}`),
  "2.16.840.1.101.3.4.2.1", "1.3.101.110", "1.3.101.112", "1.3.101.113", "1.2.3.4",
  "1.3.14.3.2.29", "1.3.14.3.2.3", "1.3.36.3.3.1.2",
];
for (const signature of signatures) {
  show(signature, () => {
    const issued = build({ signature });
    return issuers.filter(([, issuer]) => issued.checkIssued(issuer)).map(([key]) => key).join(" ");
  });
}

const proxy = extension(
  "1.3.6.1.5.5.7.1.14",
  sequence(sequence(oid("1.3.6.1.5.5.7.21.1"))),
);
const alternative = (id: string) => extension(id, sequence(bytes(0x82, Buffer.from("a.example"))));
const authority = extension("2.5.29.19", sequence(bytes(1, Buffer.from([255]))));
const subjects: [string, Uint8Array[]][] = [
  ["plain", []],
  ["proxy", [proxy]],
  ["proxy with a path length", [extension("1.3.6.1.5.5.7.1.14",
    sequence(bytes(2, Buffer.from([3])), sequence(oid("1.3.6.1.5.5.7.21.0"), bytes(4, Buffer.from("policy")))))]],
  ["proxy twice", [proxy, proxy]],
  ["proxy that cannot be read", [extension("1.3.6.1.5.5.7.1.14", bytes(4))]],
  ["proxy without a policy", [extension("1.3.6.1.5.5.7.1.14", sequence())]],
  ["proxy with more after it", [extension("1.3.6.1.5.5.7.1.14", sequence(sequence(oid("1.3.6.1.5.5.7.21.1")), bytes(5)))]],
  ["proxy with a subject name", [proxy, alternative("2.5.29.17")]],
  ["proxy with an issuer name", [proxy, alternative("2.5.29.18")]],
  ["proxy that is an authority", [proxy, authority]],
];
const usages: [string, Uint8Array[]][] = [
  ["any use", []],
  ["digitalSignature", [keyUsage(0x80, 7)]],
  ["keyCertSign", [keyUsage(0x04, 2)]],
  ["both", [keyUsage(0x84, 2)]],
  ["neither", [keyUsage(0x20, 5)]],
];
for (const [label, extensions] of subjects) {
  const found = usages.filter(([, usage]) => build({ extensions }).checkIssued(build({ extensions: usage })));
  console.log(label, "|", found.map(([usage]) => usage).join(", "));
  console.log("  as an issuer |", build({}).checkIssued(build({ extensions })));
}
