// Points of the curves as the public key of the other side.
// Node warns that X448 is experimental.
(process as any).emitWarning = () => undefined;

const { subtle } = globalThis.crypto;
const le = (number: bigint, length: number) =>
  Buffer.from(number.toString(16).padStart(length * 2, "0"), "hex").reverse();

const P = 2n ** 255n - 19n;
const Q = 2n ** 448n - 2n ** 224n - 1n;
const TOP = 1n << 255n;
const curves: [string, number, bigint, [string, bigint][]][] = [
  ["X25519", 32, 9n, [
    ["0", 0n],
    ["1", 1n],
    ["order 8, 1", 325606250916557431795983626356110631294008115727848805560023387167927233504n],
    ["order 8, 2", 39382357235489614581723060781553021112529911719440698176882885853963445705823n],
    ["p - 1", P - 1n],
    ["p", P],
    ["p + 1", P + 1n],
    ["0, top bit", TOP],
    ["1, top bit", TOP | 1n],
  ]],
  ["X448", 56, 5n, [
    ["0", 0n],
    ["1", 1n],
    ["p - 1", Q - 1n],
    ["p", Q],
    ["p + 1", Q + 1n],
  ]],
];

async function show(label: string, run: () => Promise<ArrayBuffer | CryptoKey>) {
  try {
    const value = await run();
    console.log(label, "byteLength" in value ? `${value.byteLength} bytes` : value.type);
  } catch (error: any) {
    console.log(label, error.name, error.code, error instanceof DOMException);
  }
}

for (const [name, length, base, points] of curves) {
  const pair = (await subtle.generateKey(name, false, ["deriveBits", "deriveKey"])) as CryptoKeyPair;
  for (const [point, number] of [...points, ["base", base] as [string, bigint]]) {
    const raw = le(number, length);
    const jwk = { kty: "OKP", crv: name, x: raw.toString("base64url") };
    const peers = {
      raw: await subtle.importKey("raw", raw, name, true, []),
      jwk: await subtle.importKey("jwk", jwk, name, true, []),
    };
    for (const [format, peer] of Object.entries(peers)) {
      const label = `${name} ${point} ${format}`;
      const algorithm = { name, public: peer };
      for (const bits of [length * 8, 128, 0]) {
        await show(`${label} ${bits}`, () => subtle.deriveBits(algorithm, pair.privateKey, bits));
      }
      const aes = { name: "AES-GCM", length: 256 };
      await show(`${label} key`, () =>
        subtle.deriveKey(algorithm, pair.privateKey, aes, false, ["encrypt"]));
    }
  }
}
