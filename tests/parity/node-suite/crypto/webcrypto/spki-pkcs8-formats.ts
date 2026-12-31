// SPKI and PKCS#8 of the EC, Edwards and Montgomery algorithms: both ways, the
// use of the imported keys, and the refusals.
import { createPrivateKey, createPublicKey, generateKeyPairSync } from "node:crypto";

(process as any).emitWarning = () => undefined;

const { subtle } = globalThis.crypto;
const data = new TextEncoder().encode("message");
const bytes = (text: string) => Buffer.from(text, "hex");

async function show(label: string, run: () => unknown) {
  try {
    console.log(label, await run());
  } catch (error: any) {
    console.log(label, error.name, error.message);
  }
}
const describe = (key: any) =>
  `${key.type} ${JSON.stringify(key.algorithm)} ${key.extractable} [${key.usages}]`;

const kinds: [string, any, any, string[], string[]][] = [
  ["ed25519", {}, "Ed25519", ["sign"], ["verify"]],
  ["ed448", {}, "Ed448", ["sign"], ["verify"]],
  ["x25519", {}, "X25519", ["deriveBits"], []],
  ["x448", {}, "X448", ["deriveBits"], []],
  ...["P-256", "P-384", "P-521"].flatMap((namedCurve): any[] => [
    ["ec", { namedCurve }, { name: "ECDSA", namedCurve }, ["sign"], ["verify"]],
    ["ec", { namedCurve }, { name: "ECDH", namedCurve }, ["deriveBits"], []],
  ]),
];

for (const [, , algorithm, privateUsages, publicUsages] of kinds) {
  const name = algorithm.name ?? algorithm;
  const pair = (await subtle.generateKey(algorithm, true, [
    ...privateUsages,
    ...publicUsages,
  ] as any)) as CryptoKeyPair;
  const pkcs8 = Buffer.from(await subtle.exportKey("pkcs8", pair.privateKey));
  const spki = Buffer.from(await subtle.exportKey("spki", pair.publicKey));
  const raw = Buffer.from(await subtle.exportKey("raw", pair.publicKey));
  const jwk = (await subtle.exportKey("jwk", pair.privateKey)) as any;
  console.log("==", name, algorithm.namedCurve ?? "", pkcs8.length, spki.length, raw.length);

  const object = typeof algorithm === "string" ? { name: algorithm.toLowerCase() } : algorithm;
  const read = (format: any, key: any, usages: any, extractable = true) =>
    subtle.importKey(format, key, object, extractable, usages);
  const secret = await read("pkcs8", pkcs8, privateUsages);
  const known = await read("spki", spki, publicUsages);
  console.log(describe(secret), describe(known));
  console.log(
    "again",
    Buffer.from(await subtle.exportKey("pkcs8", secret)).equals(pkcs8),
    Buffer.from(await subtle.exportKey("spki", known)).equals(spki),
    ((await subtle.exportKey("jwk", secret)) as any).d === jwk.d,
  );
  if (!/448/.test(name)) {
    console.log(
      "node:crypto",
      createPrivateKey({ key: pkcs8, format: "der", type: "pkcs8" }).asymmetricKeyType,
      createPublicKey({ key: spki, format: "der", type: "spki" }).asymmetricKeyType,
    );
  }

  // Each form of the private key with each form of the public one.
  const options: any = { name, hash: "SHA-256" };
  const outcomes = [];
  for (const [f, k] of [["pkcs8", pkcs8], ["jwk", jwk]]) {
    const own = await read(f, k, privateUsages, false);
    for (const [g, q] of [["spki", spki], ["raw", raw], ["raw-public", raw]]) {
      const other = await read(g, q, publicUsages);
      if (publicUsages.length) {
        const signature = await subtle.sign(options, own, data);
        outcomes.push(await subtle.verify(options, other, signature, data));
      } else {
        const bits = await subtle.deriveBits({ name, public: other } as any, own, 256);
        const same = await subtle.deriveBits(
          { name, public: pair.publicKey } as any,
          pair.privateKey,
          256,
        );
        outcomes.push(Buffer.from(bits).equals(Buffer.from(same)));
      }
    }
    await show(`${f}, not extractable`, () => subtle.exportKey(f as any, own));
  }
  console.log("used", outcomes.join());

  for (const format of ["raw", "raw-public", "spki"] as any[]) {
    await show(`export private as ${format}`, () => subtle.exportKey(format, secret));
  }
  await show("export public as pkcs8", () => subtle.exportKey("pkcs8", known));
  await show("no usages", () => read("pkcs8", pkcs8, []));
  await show("private with other usages", () => read("pkcs8", pkcs8, ["encrypt"]));
  await show("public with private usages", () => read("spki", spki, privateUsages));
  await show("raw with private usages", () => read("raw", raw, privateUsages));
  await show("usages before data", () => read("spki", bytes("30"), ["encrypt"]));
  await show("text", () => read("pkcs8", "text", privateUsages));

  const more = Buffer.concat([pkcs8, bytes("00")]);
  await show("bytes after pkcs8", async () => describe(await read("pkcs8", more, privateUsages)));
  const mores = Buffer.concat([spki, bytes("00")]);
  await show("bytes after spki", async () => describe(await read("spki", mores, publicUsages)));
  for (const [label, key] of [["empty", pkcs8.subarray(0, 0)], ["cut", pkcs8.subarray(0, 20)], ["spki", spki]] as any) {
    await show(`pkcs8: ${label}`, () => read("pkcs8", key, privateUsages));
  }
  for (const [label, key] of [["empty", spki.subarray(0, 0)], ["cut", spki.subarray(0, 20)], ["pkcs8", pkcs8]] as any) {
    await show(`spki: ${label}`, () => read("spki", key, publicUsages));
  }
  await show("raw: short", () => read("raw", raw.subarray(1), publicUsages));
  await show("raw: empty", () => read("raw", raw.subarray(0, 0), publicUsages));

  // The keys of another type or curve.
  for (const [type, parameters] of [
    ["ed25519", {}],
    ["x25519", {}],
    ["ec", { namedCurve: "P-256" }],
    ["ec", { namedCurve: "P-384" }],
    ["rsa", { modulusLength: 1024 }],
  ] as any) {
    const curve = parameters.namedCurve ?? "";
    if (type === name.toLowerCase() || (curve && curve === algorithm.namedCurve)) continue;
    const other: any = generateKeyPairSync(type, parameters);
    const der = other.privateKey.export({ format: "der", type: "pkcs8" });
    await show(`pkcs8: ${type} ${curve}`, () => read("pkcs8", der, privateUsages));
    const publicDer = other.publicKey.export({ format: "der", type: "spki" });
    await show(`spki: ${type} ${curve}`, () => read("spki", publicDer, publicUsages));
  }
}

// RFC 8410, section 10.3: a private key, and the same with its public key.
const seed = "0420d4ee72dbf913584ad5b6d8f1f769f8ad3afe7c28cbf1d4fbe097a88f44755842";
const publicKey = "19bf44096984cdfe8541bac167dc3b96c85086aa30b6b6cb0c5c38ad703166e1";
for (const [label, der] of [
  ["version 0", `302e020100300506032b65700422${seed}`],
  ["version 1", `3051020101300506032b65700422${seed}812100${publicKey}`],
  ["version 5", `302e020105300506032b65700422${seed}`],
  ["parameters", `3030020100300706032b657005000422${seed}`],
  ["bare key", `302c020100300506032b65700420${seed.slice(4)}`],
]) {
  await show(label, async () => {
    const key = await subtle.importKey("pkcs8", bytes(der), "Ed25519", true, ["sign"]);
    const signature = Buffer.from(await subtle.sign("Ed25519", key, data)).toString("hex");
    const x = Buffer.from(((await subtle.exportKey("jwk", key)) as any).x, "base64url");
    const known = await subtle.importKey("raw", x, "Ed25519", true, ["verify"]);
    const spki = Buffer.from(await subtle.exportKey("spki", known)).toString("hex");
    const again = Buffer.from(await subtle.exportKey("pkcs8", key)).toString("hex");
    return [signature, spki, again].join("\n");
  });
}
