// Output encodings, point formats and string keys follow node's `encode`,
// `getFormat` and `Buffer.from`, whatever the type of the argument.
import * as crypto from "node:crypto";

const { ECDH } = crypto;
const attempt = (label: string, run: () => unknown) => {
  try {
    const value: any = run();
    console.log(label, Buffer.isBuffer(value) ? `<${value.toString("hex")}>` : JSON.stringify(value));
  } catch (e: any) {
    console.log(label, `${e.name} ${e.code}: ${e.message}`);
  }
};

const curve = "secp384r1";
const key: any = crypto.createECDH(curve);
key.setPrivateKey("02", "hex");
const point = key.getPublicKey();
const peer: any = crypto.createECDH(curve);
peer.setPrivateKey("03", "hex");
const peerPoint = peer.getPublicKey();
const convert: any = ECDH.convertKey;

const encodings: [string, any][] = [
  ["undefined", undefined], ["null", null], ["false", false], ["0", 0], ["-0", -0], ["NaN", NaN], ["0n", 0n], ["empty", ""],
  ["buffer", "buffer"], ["HEX", "HEX"], ["['hex']", ["hex"]], ["new String", new String("hex")],
  ["toString", { toString: () => "hex" }],
  ["1", 1], ["true", true], ["{}", {}], ["[]", []], ["Buffer", "Buffer"], ["nope", "nope"],
  ["lone", "\ud83d"], ["symbol", Symbol("x")],
  ["throws", { toString() { throw new RangeError("boom"); } }],
];
for (const [name, encoding] of encodings) {
  attempt(`getPrivateKey ${name}`, () => key.getPrivateKey(encoding));
  attempt(`getPublicKey ${name}`, () => key.getPublicKey(encoding, "compressed"));
  attempt(`computeSecret ${name}`, () => key.computeSecret(peerPoint, undefined, encoding));
  attempt(`convertKey ${name}`, () => ECDH.convertKey(point, curve, undefined, encoding, "compressed"));
  attempt(`generateKeys ${name}`, () => typeof crypto.createECDH(curve).generateKeys(encoding));
}

const formats: [string, any][] = [
  ["undefined", undefined], ["null", null], ["false", false], ["0", 0], ["empty", ""], ["uncompressed", "uncompressed"],
  ["1", 1], ["-1.5", -1.5], ["true", true], ["{}", {}], ["[]", []], ["['compressed']", ["compressed"]],
  ["COMPRESSED", "COMPRESSED"], ["symbol", Symbol("x")],
];
for (const [name, format] of formats) {
  attempt(`format getPublicKey ${name}`, () => key.getPublicKey(undefined, format).length);
  attempt(`format convertKey ${name}`, () => convert(point, curve, undefined, undefined, format).length);
  attempt(`format generateKeys ${name}`, () => crypto.createECDH(curve).generateKeys(undefined, format).length);
}

// The encoding conversion may call back into the same handle.
attempt("reentrant", () => key.getPrivateKey({ toString: () => (key.getPrivateKey("hex") === "02" ? "hex" : "nope") }));

// Input encodings: only a non-empty string names one.
for (const [name, encoding] of [["1", 1], ["null", null], ["{}", {}], ["empty", ""], ["buffer", "buffer"], ["nope", "nope"], ["new String", new String("hex")]] as any[]) {
  attempt(`setPrivateKey ${name}`, () => peer.setPrivateKey("61", encoding).getPrivateKey("hex"));
}
for (const text of ["\u{1F600}", "\u00e9\u20ac\u{1F600}", "a\ud83d", "\ud83d"]) {
  for (const encoding of ["latin1", "binary", "ascii", "utf8", "utf16le"] as any[]) {
    const label = `${JSON.stringify(text)} ${encoding}`;
    attempt(`ecdh ${label}`, () => peer.setPrivateKey(text, encoding).getPrivateKey("hex"));
    attempt(`secret ${label}`, () => crypto.createSecretKey(text, encoding).export().toString("hex"));
    attempt(`cipher ${label}`, () => {
      const cipher = crypto.createCipheriv("aes-128-cbc", Buffer.alloc(16), Buffer.alloc(16));
      return cipher.update(text, encoding, "hex") + cipher.final("hex");
    });
    attempt(`verify ${label}`, () => {
      const { publicKey } = crypto.generateKeyPairSync("ec", { namedCurve: curve });
      return crypto.createVerify("sha256").update("x").verify(publicKey, text, encoding);
    });
  }
}
attempt("secret lone", () => crypto.createSecretKey("\ud83d" as any).export().toString("hex"));
// An encoding beside bytes is ignored.
attempt("secret bytes", () => (crypto.createSecretKey as any)(Buffer.from("6162"), "hex").export().toString("hex"));
attempt("cipher bytes", () => {
  const cipher: any = crypto.createCipheriv("aes-128-cbc", Buffer.alloc(16), Buffer.alloc(16));
  return cipher.update(Buffer.from([0xc3, 0xff]), "latin1", "hex") + cipher.final("hex");
});

// An empty key converts to "" before the curve name or output encoding is read.
for (const empty of [Buffer.alloc(0), ""]) {
  for (const name of [curve, "nope", ""]) {
    attempt(`empty ${typeof empty} ${name}`, () => ECDH.convertKey(empty, name));
    attempt(`empty output ${typeof empty} ${name}`, () => convert(empty, name, undefined, "nope"));
    attempt(`empty input ${typeof empty} ${name}`, () => convert(empty, name, "nope"));
    attempt(`empty format ${typeof empty} ${name}`, () => convert(empty, name, undefined, undefined, "nope"));
  }
  attempt("empty non-string curve", () => convert(empty, 1));
}
