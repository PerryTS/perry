// Which encodings of an SPKI or PKCS#8 importKey reads, and as which key: fields
// that do not belong there, unused bits, long lengths, scalars of other lengths,
// the forms of a point, and curves and algorithms that do not fit.
(process as any).emitWarning = () => undefined;
const { subtle } = globalThis.crypto;

type Part = string | number;
const hex = (part: Part) =>
  typeof part === "string" ? part : part.toString(16).padStart(2, "0");
const long = (tag: Part, ...parts: Part[]) => {
  const content = parts.map(hex).join("");
  return hex(tag) + "82" + (content.length / 2).toString(16).padStart(4, "0") + content;
};
const der = (tag: Part, ...parts: Part[]) => {
  const content = parts.map(hex).join("");
  const length = content.length / 2;
  return hex(tag) + (length < 128 ? "" : "81") + hex(length) + content;
};
const sequence = (...parts: Part[]) => der(0x30, ...parts);
const octets = (...parts: Part[]) => der(4, ...parts);
const bits = (unused: number, key: string) => der(3, unused, key);
const pkcs8 = (algorithm: string, key: string, ...rest: string[]) =>
  sequence("020100", algorithm, octets(key), ...rest);
const pkcs8v1 = (algorithm: string, key: string, ...rest: string[]) =>
  sequence("020101", algorithm, octets(key), ...rest);

const ecId = "06072a8648ce3d0201";
const p256 = "06082a8648ce3d030107";
const p384 = "06052b81040022";
const ec = sequence(ecId, p256);
const okp = (last: string) => sequence("06032b65" + last);
const NULL = "0500";
const attribute = "a009300706012a31020500";

// Its y is even, and that of the small one odd.
const point = "0491fec10a4c621c8a78a045d476311f29c9d621bda1015a6c9b35314b1848fc8ffe687382a0481d7e18825bdbb81c1ea7d90b68a495834c35a6994a3651a43f64";
const x = point.slice(2, 66);
const d = "4151cd8dc526e29e8519e1349550e642e68b849b4b3b8f9b1837b66381c0a2d7";
const small = "0a";
const smallPoint = "04cef66d6b2a3a993e591214d1ea223fb545ca6c471c48306e4c36069404c5723f878662a229aaae906e123cdd9d3b4c10590ded29fe751eeeca34bbaa44af0773";
const own = (key: string, unused = 0) => der(0xa1, bits(unused, key));
const ecKey = (digits: string, ...rest: string[]) => sequence("020101", octets(digits), ...rest);
const key = ecKey(d, own(point));

const ed25519 = "07".repeat(32);
const x25519Public = "13be4feaeaf204c7fd3358fc9c00721881d174278128227ec674f37f7fe97b6d";
const x448Public = "02e0e2f24768d9c5f3db3b49bb260404611ab670c112974cefb817c4c832ea5594e77752bd084eca35df7b4716421418713821c5fe3c955e";
const ed25519Public = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";
const ed448Public = "ad0692223bdadb268277bce67d1fe86555acf1535275f07126f5d3485dab4d6af0b7ac976c6d8d60a0d38676ba19969aabd6a793a92b9d7400";

const E256 = { name: "ECDSA", namedCurve: "P-256" };
const E384 = { name: "ECDSA", namedCurve: "P-384" };
const DH = { name: "ECDH", namedCurve: "P-256" };

const cases: [string, any, "pkcs8" | "spki", string][] = [
  // After the key.
  ["attributes", "Ed25519", "pkcs8", pkcs8(okp("70"), octets(ed25519), attribute)],
  ["no attributes", "Ed25519", "pkcs8", pkcs8(okp("70"), octets(ed25519), "a000")],
  ["bad attributes", "Ed25519", "pkcs8", pkcs8(okp("70"), octets(ed25519), "a0020500")],
  ["bad value", "Ed25519", "pkcs8", pkcs8(okp("70"), octets(ed25519), "a009300706012a310205ff")],
  ["NULL", "Ed25519", "pkcs8", pkcs8(okp("70"), octets(ed25519), NULL)],
  ["a byte", "X25519", "pkcs8", pkcs8(okp("6e"), octets(ed25519), "ff")],
  ["[2]", "X25519", "pkcs8", pkcs8(okp("6e"), octets(ed25519), "a200")],
  ["[1] in version 0", "X25519", "pkcs8", pkcs8(okp("6e"), octets(ed25519), der(0x81, 0, x25519Public))],
  ["[1] in version 1", "X25519", "pkcs8", pkcs8v1(okp("6e"), octets(ed25519), der(0x81, 0, x25519Public))],
  ["[1] of another key", "X25519", "pkcs8", pkcs8v1(okp("6e"), octets(ed25519), "81020707")],
  ["[1] around the bits", "X25519", "pkcs8", pkcs8v1(okp("6e"), octets(ed25519), own(x25519Public))],
  ["[1], 9 unused", "X25519", "pkcs8", pkcs8v1(okp("6e"), octets(ed25519), der(0x81, 9, x25519Public))],
  ["after the inner key", "Ed25519", "pkcs8", pkcs8(okp("70"), octets(ed25519) + NULL)],
  ["long length", "Ed25519", "pkcs8", pkcs8(okp("70"), long(4, ed25519))],
  ["long algorithm", "Ed25519", "pkcs8", pkcs8(long(0x30, "06032b6570"), octets(ed25519))],
  ["other algorithm", "Ed25519", "pkcs8", pkcs8(okp("6e"), octets(ed25519))],
  ["other, short", "Ed25519", "pkcs8", pkcs8(okp("6e"), octets(ed25519.slice(2)))],
  ["unknown algorithm", "Ed25519", "pkcs8", pkcs8(sequence("06042b657001"), octets(ed25519))],
  ["EC as Ed25519", "Ed25519", "pkcs8", pkcs8(ec, key)],
  ["NULL parameters", "Ed448", "pkcs8", pkcs8(sequence("06032b6571", NULL), octets("07".repeat(57)))],

  ["after the bits", "Ed25519", "spki", sequence(okp("70"), bits(0, ed25519Public), NULL)],
  ["8 unused", "Ed25519", "spki", sequence(okp("70"), bits(8, ed25519Public))],
  ["255 unused", "Ed448", "spki", sequence(okp("71"), bits(255, ed448Public))],
  ["7 unused", "Ed448", "spki", sequence(okp("71"), bits(7, ed448Public))],
  ["1 unused", "X25519", "spki", sequence(okp("6e"), bits(1, x25519Public))],
  ["4 unused", "X25519", "spki", sequence(okp("6e"), bits(4, x25519Public))],
  ["7 unused", "X448", "spki", sequence(okp("6f"), bits(7, x448Public))],
  ["8 unused", "X448", "spki", sequence(okp("6f"), bits(8, x448Public))],
  ["long lengths", "X25519", "spki", long(0x30, okp("6e"), long(3, 0, x25519Public))],

  ["1 unused, even y", E256, "spki", sequence(ec, bits(1, point))],
  ["1 unused, odd y", E256, "spki", sequence(ec, bits(1, smallPoint))],
  ["8 unused", E256, "spki", sequence(ec, bits(8, point))],
  ["after the bits", DH, "spki", sequence(ec, bits(0, point), NULL)],
  ["after the curve", E256, "spki", sequence(sequence(ecId, p256, NULL), bits(0, point))],
  ["compressed", E256, "spki", sequence(ec, bits(0, "02" + x))],
  ["form 5", E256, "spki", sequence(ec, bits(0, "05" + x))],
  ["hybrid", E256, "spki", sequence(ec, bits(0, "06" + point.slice(2)))],
  ["hybrid, other y", E256, "spki", sequence(ec, bits(0, "07" + point.slice(2)))],
  ["infinity", E256, "spki", sequence(ec, bits(0, "00"))],
  ["other curve", E384, "spki", sequence(ec, bits(0, point))],
  ["key of another curve", E256, "spki", sequence(sequence(ecId, p384), bits(0, point))],
  ["unknown curve", E256, "spki", sequence(sequence(ecId, "06022a03"), bits(0, point))],
  ["no curve", E256, "spki", sequence(sequence(ecId), bits(0, point))],
  ["unknown algorithm", E256, "spki", sequence(sequence("06022a03", p256), bits(0, point))],
  ["Ed25519 as EC", E256, "spki", sequence(okp("70"), bits(0, ed25519Public))],

  ["plain", E256, "pkcs8", pkcs8(ec, key)],
  ["bad attributes", E256, "pkcs8", pkcs8(ec, key, "a0020500")],
  ["[2]", DH, "pkcs8", pkcs8(ec, key, "a200")],
  ["version 1, no public key", E256, "pkcs8", pkcs8v1(ec, key)],
  ["version 1, attributes", DH, "pkcs8", pkcs8v1(ec, key, attribute, "81020007")],
  ["inner version 0", E256, "pkcs8", pkcs8(ec, sequence("020100", octets(d), own(point)))],
  ["inner version 2", E256, "pkcs8", pkcs8(ec, sequence("020102", octets(d), own(point)))],
  ["inner version 256", E256, "pkcs8", pkcs8(ec, sequence("02020100", octets(d), own(point)))],
  ["padded inner version", E256, "pkcs8", pkcs8(ec, sequence("02020001", octets(d), own(point)))],
  ["inner version -1, padded", E256, "pkcs8", pkcs8(ec, sequence("0202ffff", octets(d), own(point)))],
  ["long inner version", E256, "pkcs8", pkcs8(ec, sequence("02057fffffffff", octets(d), own(point)))],
  ["after the inner key", E256, "pkcs8", pkcs8(ec, key + "00")],
  ["zero before the scalar", E256, "pkcs8", pkcs8(ec, ecKey("0000" + d, own(point)))],
  ["short scalar", E256, "pkcs8", pkcs8(ec, ecKey(small, own(smallPoint)))],
  ["short scalar alone", DH, "pkcs8", pkcs8(ec, ecKey(small))],
  ["scalar 0", E256, "pkcs8", pkcs8(ec, ecKey("00".repeat(32)))],
  ["scalar too large", E256, "pkcs8", pkcs8(ec, ecKey("ff".repeat(32)))],
  ["long lengths", E256, "pkcs8", long(0x30, "020100", ec, octets(long(0x30, "020101", long(4, d))))],
  ["other public key", E256, "pkcs8", pkcs8(ec, ecKey(d, own(smallPoint)))],
  ["1 unused, even y", E256, "pkcs8", pkcs8(ec, ecKey(d, own(point, 1)))],
  ["1 unused, odd y", E256, "pkcs8", pkcs8(ec, ecKey(small, own(smallPoint, 1)))],
  ["hybrid in the key", E256, "pkcs8", pkcs8(ec, ecKey(d, own("06" + point.slice(2))))],
  ["its curve again", E256, "pkcs8", pkcs8(ec, ecKey(d, der(0xa0, p256), own(point)))],
  ["another inner curve", E256, "pkcs8", pkcs8(ec, ecKey(d, der(0xa0, p384)))],
  ["the inner curve counts", E384, "pkcs8", pkcs8(ec, ecKey(d, der(0xa0, p384)))],
  ["two inner curves", E256, "pkcs8", pkcs8(ec, ecKey(d, der(0xa0, p256, NULL)))],
  ["other curve", E384, "pkcs8", pkcs8(ec, key)],
  ["unknown curve", E256, "pkcs8", pkcs8(sequence(ecId, "06022a03"), key)],
  ["Ed25519 as EC", E256, "pkcs8", pkcs8(okp("70"), octets(ed25519))],
];

const isAgreement = (algorithm: any) => /DH|X/.test(algorithm.name ?? algorithm);

for (const [label, algorithm, format, text] of cases) {
  const usages = isAgreement(algorithm)
    ? format === "spki" ? [] : ["deriveBits"]
    : format === "spki" ? ["verify"] : ["sign"];
  const name = `${algorithm.name ?? algorithm} ${algorithm.namedCurve ?? ""} ${format}, ${label}:`;
  try {
    const data = Buffer.from(text, "hex");
    const read = await subtle.importKey(format, data, algorithm, true, usages as any);
    // Node writes a hybrid point again as one, which Perry does not.
    const form = label === "hybrid" ? "raw" : format;
    console.log(name, Buffer.from(await subtle.exportKey(form, read)).toString("hex"));
  } catch (error: any) {
    console.log(name, error.name, error.message);
  }
}

// The forms of a raw point: what comes back, and the use of the key.
const message = Buffer.from("message");
const signer = await subtle.importKey("pkcs8", Buffer.from(pkcs8(ec, key), "hex"), E256, true, ["sign"]);
const signature = await subtle.sign({ name: "ECDSA", hash: "SHA-256" }, signer, message);
const smallKey = Buffer.from(pkcs8(ec, ecKey(small)), "hex");
const agreeing = await subtle.importKey("pkcs8", smallKey, DH, true, ["deriveBits"]);
for (const format of ["raw", "raw-public"] as any[]) {
  for (const [label, text] of [
    ["uncompressed", point],
    ["compressed", "02" + x],
    ["compressed, other y", "03" + x],
    ["hybrid", "06" + point.slice(2)],
    ["hybrid, other y", "07" + point.slice(2)],
    ["form 5", "05" + x],
    ["infinity", "00"],
  ]) {
    try {
      const data = Buffer.from(text, "hex");
      const known = await subtle.importKey(format, data, E256, true, ["verify"]);
      const peer = await subtle.importKey(format, data, DH, true, []);
      console.log(
        format,
        label,
        Buffer.from(await subtle.exportKey(format, known)).toString("hex"),
        Buffer.from(await subtle.exportKey(format, peer)).toString("hex") === point,
        ((await subtle.exportKey("jwk", known)) as any).y,
        await subtle.verify({ name: "ECDSA", hash: "SHA-256" }, known, signature, message),
        Buffer.from(await subtle.deriveBits({ name: "ECDH", public: peer }, agreeing, 256)).toString("hex"),
      );
    } catch (error: any) {
      console.log(format, label, error.name, error.message);
    }
  }
}
for (const namedCurve of ["P-384", "P-521"]) {
  const algorithm = { name: "ECDSA", namedCurve };
  const pair = (await subtle.generateKey(algorithm, true, ["sign", "verify"])) as CryptoKeyPair;
  const raw = Buffer.from(await subtle.exportKey("raw", pair.publicKey));
  const short = Buffer.from(raw.subarray(0, (raw.length + 1) / 2));
  short[0] = 2 + (raw[raw.length - 1] & 1);
  const known = await subtle.importKey("raw", short, algorithm, true, ["verify"]);
  console.log(namedCurve, Buffer.from(await subtle.exportKey("raw", known)).equals(raw));
}

// Of a private key, the usages are looked at before the data, but no usages after it.
for (const [label, format, data, algorithm, usages] of [
  ["bad data, no usages", "pkcs8", Buffer.from("30", "hex"), "Ed25519", []],
  ["bad data, other usages", "pkcs8", Buffer.from("30", "hex"), "Ed25519", ["verify"]],
  ["bad EC data, no usages", "pkcs8", Buffer.from("30", "hex"), DH, []],
  ["good data, no usages", "pkcs8", Buffer.from(pkcs8(ec, key), "hex"), E256, []],
  ["bad JWK, no usages", "jwk", { kty: "OKP", crv: "Ed25519", d: "AA", x: "AA" }, "Ed25519", []],
  ["bad EC JWK, no usages", "jwk", { kty: "EC", crv: "P-256", d: "AA", x: "AA", y: "AA" }, E256, []],
] as any) {
  try {
    await subtle.importKey(format, data, algorithm, true, usages);
    console.log(label, "imported");
  } catch (error: any) {
    console.log(label, error.name, error.message);
  }
}
